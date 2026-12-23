//! Turns what the PC plays into 128 numbers. Nothing is recorded.
#![allow(unsafe_code)]

use std::f32::consts::TAU;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows_core::{GUID, Result};

/// 64 numbers for the left side and 64 for the right, low to high, each 0..=1.
pub type Levels = [f32; 128];

const FFT_LEN: usize = 2048;
const HALF_FFT: usize = FFT_LEN / 2;
const BARS: usize = 64;
const MIN_HZ: f32 = 40.0;
const MAX_HZ: f32 = 16_000.0;
const PEAK_THRESHOLD: f32 = 0.0001;
const METER_INTERVAL: Duration = Duration::from_millis(250);
const NO_PACKET_SILENCE: Duration = Duration::from_millis(100);
const SILENCE_CLOSE: Duration = Duration::from_secs(5);
const DEVICE_CHECK: Duration = Duration::from_secs(1);
const RISE_TAU: f32 = 0.030;
const FALL_TAU: f32 = 0.200;
const MAX_PACKETS_PER_CALL: usize = 256;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

struct CoMem(*mut c_void);

impl Drop for CoMem {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Pointer was returned by a COM call that allocates via CoTaskMemAlloc.
            unsafe { CoTaskMemFree(Some(self.0)) };
        }
    }
}

trait Backend {
    type Device;
    type Meter;
    type Capture;

    fn default_device(&mut self) -> Result<(String, Self::Device)>;
    fn open_meter(&mut self, device: &Self::Device) -> Result<Self::Meter>;
    fn peak(&mut self, meter: &Self::Meter) -> Result<f32>;
    /// Returns `Ok(None)` when the shared mix format is not 32-bit float with 1..=8 channels.
    fn open_capture(&mut self, device: &Self::Device) -> Result<Option<(Self::Capture, f32)>>;
    /// Reads one packet into `left`/`right`. Returns `Ok(None)` when no packet is waiting, or
    /// `Ok(Some(peak))` for a packet (`0.0` when marked silent).
    fn read_packet(
        &mut self,
        capture: &mut Self::Capture,
        left: &mut [f32; FFT_LEN],
        right: &mut [f32; FFT_LEN],
    ) -> Result<Option<f32>>;
    fn drop_all(&mut self);
}

#[derive(Default)]
struct Wasapi {
    enumerator: Option<IMMDeviceEnumerator>,
    // Ear belongs to one thread with COM started.
    _not_send_sync: PhantomData<*const ()>,
}

struct WasapiCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
}

impl Drop for WasapiCapture {
    fn drop(&mut self) {
        // SAFETY: Valid COM interface; ignore stop errors during teardown.
        let _ = unsafe { self.client.Stop() };
    }
}

impl Wasapi {
    fn enumerator(&mut self) -> Result<&IMMDeviceEnumerator> {
        if let Some(ref e) = self.enumerator {
            return Ok(e);
        }
        // SAFETY: Caller's thread has COM initialized.
        let e: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(self.enumerator.insert(e))
    }
}

impl Backend for Wasapi {
    type Device = IMMDevice;
    type Meter = IAudioMeterInformation;
    type Capture = WasapiCapture;

    fn default_device(&mut self) -> Result<(String, Self::Device)> {
        let enumerator = self.enumerator()?;
        // SAFETY: Valid COM call on enumerator.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
        // SAFETY: Valid COM call; returned PWSTR is freed by CoMem.
        let raw_id = unsafe { device.GetId()? };
        let _guard = CoMem(raw_id.0.cast());
        // SAFETY: raw_id is a valid NUL-terminated UTF-16 string until _guard drops.
        let id = unsafe { raw_id.to_string() }.unwrap_or_default();
        Ok((id, device))
    }

    fn open_meter(&mut self, device: &Self::Device) -> Result<Self::Meter> {
        // SAFETY: Valid COM call on device.
        unsafe { device.Activate(CLSCTX_ALL, None) }
    }

    fn peak(&mut self, meter: &Self::Meter) -> Result<f32> {
        // SAFETY: Valid COM call on meter.
        unsafe { meter.GetPeakValue() }
    }

    fn open_capture(&mut self, device: &Self::Device) -> Result<Option<(Self::Capture, f32)>> {
        // SAFETY: Valid COM call on device.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
        // SAFETY: Valid COM call; returned WAVEFORMATEX is freed by CoMem.
        let fmt_ptr = unsafe { client.GetMixFormat()? };
        let _guard = CoMem(fmt_ptr.cast());
        let Some((rate, channels)) = parse_mix_format(fmt_ptr) else {
            return Ok(None);
        };
        // SAFETY: fmt_ptr is the device's shared mix format and lives until _guard drops.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                fmt_ptr,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Some((
                WasapiCapture {
                    client,
                    capture,
                    channels,
                },
                rate,
            )))
        }
    }

    fn read_packet(
        &mut self,
        capture: &mut Self::Capture,
        left: &mut [f32; FFT_LEN],
        right: &mut [f32; FFT_LEN],
    ) -> Result<Option<f32>> {
        // SAFETY: Valid COM call on active capture client.
        if unsafe { capture.capture.GetNextPacketSize()? } == 0 {
            return Ok(None);
        }
        let mut ptr = std::ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        // SAFETY: Valid COM call; buffer is released unconditionally right after reading.
        unsafe {
            capture
                .capture
                .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)?;
        }
        let n = frames as usize;
        let peak = if n == 0 {
            0.0
        } else if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || ptr.is_null() {
            push_silence(left, n);
            push_silence(right, n);
            0.0
        } else if let Some(bytes) = n
            .checked_mul(capture.channels)
            .and_then(|c| c.checked_mul(4))
        {
            // SAFETY: WASAPI guarantees `frames * channels * 4` readable bytes until ReleaseBuffer.
            let raw = unsafe { std::slice::from_raw_parts(ptr, bytes) };
            push_interleaved_f32(raw, capture.channels, left, right)
        } else {
            0.0
        };
        // SAFETY: Matches the successful GetBuffer call above.
        unsafe { capture.capture.ReleaseBuffer(frames)? };
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(peak))
    }

    fn drop_all(&mut self) {
        self.enumerator = None;
    }
}

/// Validates shared-mode 32-bit float format with 1..=8 channels and returns `(rate, channels)`.
fn parse_mix_format(fmt_ptr: *const WAVEFORMATEX) -> Option<(f32, usize)> {
    if fmt_ptr.is_null() {
        return None;
    }
    // SAFETY: Caller obtained non-null fmt_ptr from GetMixFormat; WAVEFORMATEX is packed(1).
    let wfx = unsafe { std::ptr::read_unaligned(fmt_ptr) };
    let channels = usize::from(wfx.nChannels);
    let rate = wfx.nSamplesPerSec;
    let bits = wfx.wBitsPerSample;
    let block = usize::from(wfx.nBlockAlign);
    let tag = u32::from(wfx.wFormatTag);
    let cb_size = usize::from(wfx.cbSize);

    if !(1..=8).contains(&channels) || rate == 0 || bits != 32 || block != channels * 4 {
        return None;
    }
    let is_float = if tag == WAVE_FORMAT_IEEE_FLOAT {
        true
    } else if tag == WAVE_FORMAT_EXTENSIBLE && cb_size >= 22 {
        // SAFETY: cbSize >= 22 guarantees WAVEFORMATEXTENSIBLE layout follows WAVEFORMATEX.
        let ext = unsafe { std::ptr::read_unaligned(fmt_ptr.cast::<WAVEFORMATEXTENSIBLE>()) };
        let sub = ext.SubFormat;
        sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        false
    };
    is_float.then_some((rate as f32, channels))
}

struct CaptureState<C> {
    cap: C,
    rate: f32,
    left: [f32; FFT_LEN],
    right: [f32; FFT_LEN],
    last_packet: Instant,
    last_sound: Instant,
}

struct Active<B: Backend> {
    device_id: String,
    device: B::Device,
    meter: B::Meter,
    capture: Option<CaptureState<B::Capture>>,
    unsupported_format: bool,
    next_meter_check: Instant,
}

struct Core<B: Backend> {
    backend: B,
    active: Option<Active<B>>,
    next_device_check: Option<Instant>,
    levels: Levels,
    last_hear: Option<Instant>,
}

impl<B: Backend> Core<B> {
    fn new(backend: B) -> Self {
        Self {
            backend,
            active: None,
            next_device_check: None,
            levels: [0.0; 128],
            last_hear: None,
        }
    }

    fn reset(&mut self, now: Instant) {
        self.active = None;
        self.backend.drop_all();
        self.next_device_check = Some(now + DEVICE_CHECK);
    }

    fn sync_device(&mut self, now: Instant) {
        let Ok((id, device)) = self.backend.default_device() else {
            self.reset(now);
            return;
        };
        if self.active.as_ref().is_some_and(|a| a.device_id == id) {
            return;
        }
        // Drop old capture/meter before opening the new device.
        self.active = None;
        let Ok(meter) = self.backend.open_meter(&device) else {
            self.reset(now);
            return;
        };
        self.active = Some(Active {
            device_id: id,
            device,
            meter,
            capture: None,
            unsupported_format: false,
            next_meter_check: now,
        });
    }

    fn sample_target(&mut self, now: Instant) -> Levels {
        let Some(active) = self.active.as_mut() else {
            return [0.0; 128];
        };
        if active.capture.is_none() && !active.unsupported_format && now >= active.next_meter_check
        {
            active.next_meter_check = now + METER_INTERVAL;
            let peak = match self.backend.peak(&active.meter) {
                Ok(p) => p,
                Err(_) => {
                    self.reset(now);
                    return [0.0; 128];
                }
            };
            if peak.is_finite() && peak > PEAK_THRESHOLD {
                match self.backend.open_capture(&active.device) {
                    Ok(Some((cap, rate))) => {
                        active.capture = Some(CaptureState {
                            cap,
                            rate,
                            left: [0.0; FFT_LEN],
                            right: [0.0; FFT_LEN],
                            last_packet: now,
                            last_sound: now,
                        });
                    }
                    Ok(None) => active.unsupported_format = true,
                    Err(_) => {
                        self.reset(now);
                        return [0.0; 128];
                    }
                }
            }
        }

        let Some(cap) = active.capture.as_mut() else {
            return [0.0; 128];
        };

        for _ in 0..MAX_PACKETS_PER_CALL {
            match self
                .backend
                .read_packet(&mut cap.cap, &mut cap.left, &mut cap.right)
            {
                Ok(None) => break,
                Ok(Some(peak)) => {
                    cap.last_packet = now;
                    if peak.is_finite() && peak > PEAK_THRESHOLD {
                        cap.last_sound = now;
                    }
                }
                Err(_) => {
                    self.reset(now);
                    return [0.0; 128];
                }
            }
        }

        if now.saturating_duration_since(cap.last_sound) >= SILENCE_CLOSE {
            active.capture = None;
            active.next_meter_check = now + METER_INTERVAL;
            return [0.0; 128];
        }
        if now.saturating_duration_since(cap.last_packet) >= NO_PACKET_SILENCE {
            cap.left.fill(0.0);
            cap.right.fill(0.0);
            return [0.0; 128];
        }
        bands(&cap.left, &cap.right, cap.rate)
    }

    fn hear(&mut self, now: Instant) -> Levels {
        if self.next_device_check.is_none_or(|t| now >= t) {
            self.next_device_check = Some(now + DEVICE_CHECK);
            self.sync_device(now);
        }
        let target = self.sample_target(now);
        let dt = self.last_hear.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        self.last_hear = Some(now);
        smooth(&mut self.levels, &target, dt);
        self.levels
    }

    #[cfg(test)]
    fn is_open(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.capture.is_some())
    }

    #[cfg(test)]
    fn captured_peak(&self) -> f32 {
        self.active
            .as_ref()
            .and_then(|a| a.capture.as_ref())
            .map(|c| {
                c.left
                    .iter()
                    .chain(c.right.iter())
                    .fold(0.0f32, |m, &v| m.max(v.abs()))
            })
            .unwrap_or(0.0)
    }
}

/// Listens to the default speaker while something plays. Belongs to one thread with COM started.
pub struct Ear(Core<Wasapi>);

impl Default for Ear {
    fn default() -> Self {
        Self::new()
    }
}

impl Ear {
    pub fn new() -> Ear {
        Ear(Core::new(Wasapi::default()))
    }

    /// The levels right now. Called for every picture.
    pub fn hear(&mut self, now: Instant) -> Levels {
        self.0.hear(now)
    }
}

/// The levels of the newest samples of both sides, not smoothed.
pub fn bands(left: &[f32], right: &[f32], rate: f32) -> Levels {
    if !rate.is_finite() || rate <= 0.0 {
        return [0.0; 128];
    }

    let l = &left[left.len().saturating_sub(FFT_LEN)..];
    let r = &right[right.len().saturating_sub(FFT_LEN)..];
    let l_off = FFT_LEN - l.len();
    let r_off = FFT_LEN - r.len();

    let mut buf = [(0.0f32, 0.0f32); FFT_LEN];
    for (i, slot) in buf.iter_mut().enumerate() {
        let w = 0.5 * (1.0 - (TAU * i as f32 / FFT_LEN as f32).cos());
        let lv = if i >= l_off {
            finite(l[i - l_off])
        } else {
            0.0
        };
        let rv = if i >= r_off {
            finite(r[i - r_off])
        } else {
            0.0
        };
        *slot = (lv * w, rv * w);
    }

    fft(&mut buf);

    // Separate the two real spectra packed in real/imaginary parts; scale so a full-scale sine is 1.
    let scale = 2.0 / FFT_LEN as f32;
    let mut l_mag = [0.0f32; HALF_FFT + 1];
    let mut r_mag = [0.0f32; HALF_FFT + 1];
    l_mag[0] = buf[0].0.abs() * scale;
    r_mag[0] = buf[0].1.abs() * scale;
    l_mag[HALF_FFT] = buf[HALF_FFT].0.abs() * scale;
    r_mag[HALF_FFT] = buf[HALF_FFT].1.abs() * scale;
    for k in 1..HALF_FFT {
        let (a, b) = buf[k];
        let (c, d) = buf[FFT_LEN - k];
        l_mag[k] = (a + c).hypot(b - d) * scale;
        r_mag[k] = (b + d).hypot(c - a) * scale;
    }

    let ratio = MAX_HZ / MIN_HZ;
    let bin_hz = rate / FFT_LEN as f32;
    let mut out = [0.0f32; 128];
    for i in 0..BARS {
        let lo = MIN_HZ * ratio.powf((i as f32 - 0.5) / 63.0) / bin_hz;
        let hi = MIN_HZ * ratio.powf((i as f32 + 0.5) / 63.0) / bin_hz;
        let center = MIN_HZ * ratio.powf(i as f32 / 63.0) / bin_hz;
        out[i] = amp_to_level(bar_amp(&l_mag, lo, hi, center));
        out[BARS + i] = amp_to_level(bar_amp(&r_mag, lo, hi, center));
    }
    out
}

fn fft(buf: &mut [(f32, f32); FFT_LEN]) {
    let mut j = 0usize;
    for i in 1..FFT_LEN {
        let mut bit = FFT_LEN >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }

    let mut len = 2;
    while len <= FFT_LEN {
        let half = len / 2;
        let angle = -std::f64::consts::TAU / len as f64;
        let (w_sin, w_cos) = angle.sin_cos();
        for chunk in buf.chunks_exact_mut(len) {
            let (mut wr, mut wi) = (1.0f64, 0.0f64);
            for k in 0..half {
                let (ur, ui) = chunk[k];
                let (vr, vi) = chunk[k + half];
                let (wr32, wi32) = (wr as f32, wi as f32);
                let tr = vr * wr32 - vi * wi32;
                let ti = vr * wi32 + vi * wr32;
                chunk[k] = (ur + tr, ui + ti);
                chunk[k + half] = (ur - tr, ui - ti);
                let next_wr = wr * w_cos - wi * w_sin;
                wi = wr * w_sin + wi * w_cos;
                wr = next_wr;
            }
        }
        len <<= 1;
    }
}

fn bar_amp(mag: &[f32; HALF_FFT + 1], lo: f32, hi: f32, center: f32) -> f32 {
    if hi - lo < 1.0 {
        if !(0.0..=HALF_FFT as f32).contains(&center) {
            return 0.0;
        }
        let k = center.floor() as usize;
        if k >= HALF_FFT {
            return mag[HALF_FFT];
        }
        let t = center - k as f32;
        return mag[k] * (1.0 - t) + mag[k + 1] * t;
    }
    let first = lo.ceil().max(0.0) as usize;
    if first > HALF_FFT {
        return 0.0;
    }
    let last = (hi.floor() as usize).min(HALF_FFT);
    if first > last {
        return 0.0;
    }
    mag[first..=last].iter().copied().fold(0.0f32, f32::max)
}

fn amp_to_level(a: f32) -> f32 {
    if !a.is_finite() || a <= 0.0 {
        return 0.0;
    }
    let x = ((20.0 * a.log10() + 60.0) / 50.0).clamp(0.0, 1.0);
    x * x
}

fn smooth(levels: &mut Levels, target: &Levels, dt: f32) {
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }
    let up = 1.0 - (-dt / RISE_TAU).exp();
    let down = 1.0 - (-dt / FALL_TAU).exp();
    for (cur, &want) in levels.iter_mut().zip(target.iter()) {
        let a = if want > *cur { up } else { down };
        *cur += (want - *cur) * a;
        if want == 0.0 && *cur < 1e-6 {
            *cur = 0.0;
        }
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn push_silence(buf: &mut [f32; FFT_LEN], frames: usize) {
    if frames >= FFT_LEN {
        buf.fill(0.0);
    } else if frames > 0 {
        buf.copy_within(frames..FFT_LEN, 0);
        buf[FFT_LEN - frames..].fill(0.0);
    }
}

fn push_interleaved_f32(
    raw: &[u8],
    channels: usize,
    left: &mut [f32; FFT_LEN],
    right: &mut [f32; FFT_LEN],
) -> f32 {
    let frame_bytes = channels * 4;
    let total_frames = raw.len() / frame_bytes;
    if total_frames == 0 {
        return 0.0;
    }
    let keep = total_frames.min(FFT_LEN);
    let skip = total_frames - keep;
    if keep < FFT_LEN {
        left.copy_within(keep..FFT_LEN, 0);
        right.copy_within(keep..FFT_LEN, 0);
    }
    let dst_start = FFT_LEN - keep;
    let mut peak = 0.0f32;
    for (idx, frame) in raw.chunks_exact(frame_bytes).enumerate() {
        let l = finite(f32::from_ne_bytes([frame[0], frame[1], frame[2], frame[3]]));
        let r = if channels == 1 {
            l
        } else {
            finite(f32::from_ne_bytes([frame[4], frame[5], frame[6], frame[7]]))
        };
        peak = peak.max(l.abs()).max(r.abs());
        if idx >= skip {
            let pos = dst_start + (idx - skip);
            left[pos] = l;
            right[pos] = r;
        }
    }
    peak
}

#[cfg(test)]
fn push_samples(buf: &mut [f32; FFT_LEN], samples: &[f32]) {
    let n = samples.len();
    if n == 0 {
        return;
    }
    if n >= FFT_LEN {
        buf.copy_from_slice(&samples[n - FFT_LEN..]);
    } else {
        buf.copy_within(n..FFT_LEN, 0);
        buf[FFT_LEN - n..].copy_from_slice(samples);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use windows::Win32::Media::Audio::{AUDCLNT_E_DEVICE_INVALIDATED, WAVE_FORMAT_PCM};
    use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
    use windows_core::Error;

    fn sine(freq: f32, rate: f32, len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| (TAU * freq * i as f32 / rate).sin() * amp)
            .collect()
    }

    fn loudest(bars: &[f32]) -> (usize, f32) {
        bars.iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    }

    #[test]
    fn silence_and_invalid_rate_give_zero() {
        assert_eq!(bands(&[], &[], 48_000.0), [0.0; 128]);
        assert_eq!(bands(&[0.0; 2048], &[0.0; 2048], 48_000.0), [0.0; 128]);
        let s = sine(440.0, 48_000.0, 2048, 0.5);
        assert_eq!(bands(&s, &s, 0.0), [0.0; 128]);
        assert_eq!(bands(&s, &s, -48_000.0), [0.0; 128]);
        assert_eq!(bands(&s, &s, f32::NAN), [0.0; 128]);
    }

    #[test]
    fn low_and_high_sines_land_in_expected_bars() {
        let rate = 48_000.0;
        // Amplitude 0.1 (-20 dB) stays below the -10 dB saturation ceiling so the true peak stands out.
        let low = sine(100.0, rate, 2048, 0.1);
        let b_low = bands(&low, &low, rate);
        let (idx_low, val_low) = loudest(&b_low[..64]);
        assert!(
            (8..=11).contains(&idx_low),
            "100 Hz should peak near bar 9-10, got {idx_low} ({val_low})"
        );
        assert!(val_low > 0.5);

        let high = sine(8_000.0, rate, 2048, 0.1);
        let b_high = bands(&high, &high, rate);
        let (idx_high, val_high) = loudest(&b_high[..64]);
        assert!(
            (54..=57).contains(&idx_high),
            "8 kHz should peak near bar 56, got {idx_high} ({val_high})"
        );
        assert!(val_high > 0.5);
    }

    #[test]
    fn left_only_leaves_right_at_zero_and_vice_versa() {
        let rate = 48_000.0;
        let tone = sine(1_000.0, rate, 2048, 0.25);
        let zeros = vec![0.0; 2048];

        let left_only = bands(&tone, &zeros, rate);
        assert!(loudest(&left_only[..64]).1 > 0.5);
        assert!(left_only[64..].iter().all(|&v| v == 0.0));

        let right_only = bands(&zeros, &tone, rate);
        assert!(right_only[..64].iter().all(|&v| v == 0.0));
        assert!(loudest(&right_only[64..]).1 > 0.5);
    }

    #[test]
    fn levels_never_exceed_one_and_match_db_curve() {
        let rate = 48_000.0;
        // Exact FFT bin k = 40 -> 937.5 Hz, falls cleanly in its bar.
        let freq = 40.0 * rate / 2048.0;

        let huge = sine(freq, rate, 2048, 5.0);
        let b_huge = bands(&huge, &huge, rate);
        assert!(
            b_huge
                .iter()
                .all(|&v| v.is_finite() && (0.0..=1.0).contains(&v))
        );
        assert_eq!(loudest(&b_huge[..64]).1, 1.0);

        // Amplitude 0.1 (-20 dB): x = (-20 + 60) / 50 = 0.8, level = 0.64.
        let mid = sine(freq, rate, 2048, 0.1);
        let peak_mid = loudest(&bands(&mid, &mid, rate)[..64]).1;
        assert!(
            (peak_mid - 0.64).abs() < 0.02,
            "expected ~0.64 for -20 dB, got {peak_mid}"
        );

        // Amplitude 0.01 (-40 dB): x = (-40 + 60) / 50 = 0.4, level = 0.16.
        let quiet = sine(freq, rate, 2048, 0.01);
        let peak_quiet = loudest(&bands(&quiet, &quiet, rate)[..64]).1;
        assert!(
            (peak_quiet - 0.16).abs() < 0.02,
            "expected ~0.16 for -40 dB, got {peak_quiet}"
        );

        // Amplitude 0.001 (-60 dB): at the floor -> 0.
        let floor = sine(freq, rate, 2048, 0.001);
        assert!(loudest(&bands(&floor, &floor, rate)[..64]).1 < 1e-4);
    }

    #[test]
    fn narrow_low_bars_interpolate_between_bins() {
        let rate = 48_000.0;
        // Bin 2.5 (~58.6 Hz) sits midway between bins 2 and 3; bar 4 (~58.5 Hz) contains no integer bin.
        let freq = 2.5 * rate / 2048.0;
        let tone = sine(freq, rate, 2048, 0.1);
        let b = bands(&tone, &tone, rate);
        assert!(
            b[4] > 0.5 && b[4] < 0.7,
            "interpolated bar 4 should reflect ~-21 dB, got {}",
            b[4]
        );
        // Farther low/high bars stay well below the interpolated bar.
        assert!(b[0] < b[4] && b[12] < b[4]);
    }

    #[test]
    fn uses_newest_samples_and_pads_short_slices_with_silence() {
        let rate = 48_000.0;
        let short = sine(1_000.0, rate, 512, 0.5);
        assert!(loudest(&bands(&short, &short, rate)[..64]).1 > 0.1);

        let mut long = sine(100.0, rate, 2048, 0.5);
        long.extend(sine(8_000.0, rate, 2048, 0.5));
        let b = bands(&long, &long, rate);
        let (idx, _) = loudest(&b[..64]);
        assert!(
            (54..=57).contains(&idx),
            "expected newest 8 kHz tone, got bar {idx}"
        );
    }

    #[test]
    fn mix_format_accepts_only_32bit_float_1_to_8_channels() {
        let make = |tag: u32, ch: u16, bits: u16, cb: u16| WAVEFORMATEX {
            wFormatTag: tag as u16,
            nChannels: ch,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * u32::from(ch) * u32::from(bits / 8),
            nBlockAlign: ch * (bits / 8),
            wBitsPerSample: bits,
            cbSize: cb,
        };

        let ok_ieee = make(WAVE_FORMAT_IEEE_FLOAT, 2, 32, 0);
        assert_eq!(parse_mix_format(&raw const ok_ieee), Some((48_000.0, 2)));

        let ok_mono = make(WAVE_FORMAT_IEEE_FLOAT, 1, 32, 0);
        assert_eq!(parse_mix_format(&raw const ok_mono), Some((48_000.0, 1)));

        let ok_ext = WAVEFORMATEXTENSIBLE {
            Format: make(WAVE_FORMAT_EXTENSIBLE, 8, 32, 22),
            Samples: Default::default(),
            dwChannelMask: 0,
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        assert_eq!(
            parse_mix_format((&raw const ok_ext).cast()),
            Some((48_000.0, 8))
        );

        let bad_pcm = make(WAVE_FORMAT_PCM, 2, 16, 0);
        assert_eq!(parse_mix_format(&raw const bad_pcm), None);

        let bad_ch = make(WAVE_FORMAT_IEEE_FLOAT, 9, 32, 0);
        assert_eq!(parse_mix_format(&raw const bad_ch), None);

        let bad_ext_pcm = WAVEFORMATEXTENSIBLE {
            Format: make(WAVE_FORMAT_EXTENSIBLE, 2, 32, 22),
            Samples: Default::default(),
            dwChannelMask: 0,
            SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
        };
        assert_eq!(parse_mix_format((&raw const bad_ext_pcm).cast()), None);
    }

    #[test]
    fn mono_and_multichannel_decoding_take_first_two_channels() {
        let mut left = [0.0; FFT_LEN];
        let mut right = [0.0; FFT_LEN];
        let mono: Vec<u8> = [0.25f32, -0.5]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        let peak = push_interleaved_f32(&mono, 1, &mut left, &mut right);
        assert_eq!(peak, 0.5);
        assert_eq!(left[FFT_LEN - 2..], [0.25, -0.5]);
        assert_eq!(right[FFT_LEN - 2..], [0.25, -0.5]);

        let quad: Vec<u8> = [0.1f32, 0.2, 0.9, 0.8]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        let peak2 = push_interleaved_f32(&quad, 4, &mut left, &mut right);
        assert_eq!(peak2, 0.2);
        assert_eq!(left[FFT_LEN - 1], 0.1);
        assert_eq!(right[FFT_LEN - 1], 0.2);
    }

    type FakePacket = (Vec<f32>, Vec<f32>, f32);

    struct FakeBackend {
        device_id: String,
        device_calls: usize,
        peak_value: f32,
        peak_calls: usize,
        peak_error: Option<Error>,
        capture_supported: bool,
        capture_opens: usize,
        packets: VecDeque<Result<FakePacket>>,
        rate: f32,
        drops: usize,
    }

    impl FakeBackend {
        fn new(device_id: &str) -> Self {
            Self {
                device_id: device_id.into(),
                device_calls: 0,
                peak_value: 0.0,
                peak_calls: 0,
                peak_error: None,
                capture_supported: true,
                capture_opens: 0,
                packets: VecDeque::new(),
                rate: 48_000.0,
                drops: 0,
            }
        }
    }

    impl Backend for FakeBackend {
        type Device = String;
        type Meter = String;
        type Capture = String;

        fn default_device(&mut self) -> Result<(String, Self::Device)> {
            self.device_calls += 1;
            Ok((self.device_id.clone(), self.device_id.clone()))
        }

        fn open_meter(&mut self, device: &Self::Device) -> Result<Self::Meter> {
            Ok(device.clone())
        }

        fn peak(&mut self, _meter: &Self::Meter) -> Result<f32> {
            self.peak_calls += 1;
            if let Some(err) = self.peak_error.take() {
                return Err(err);
            }
            Ok(self.peak_value)
        }

        fn open_capture(&mut self, device: &Self::Device) -> Result<Option<(Self::Capture, f32)>> {
            self.capture_opens += 1;
            if !self.capture_supported {
                return Ok(None);
            }
            Ok(Some((device.clone(), self.rate)))
        }

        fn read_packet(
            &mut self,
            _capture: &mut Self::Capture,
            left: &mut [f32; FFT_LEN],
            right: &mut [f32; FFT_LEN],
        ) -> Result<Option<f32>> {
            match self.packets.pop_front() {
                None => Ok(None),
                Some(Err(e)) => Err(e),
                Some(Ok((l, r, peak))) => {
                    push_samples(left, &l);
                    push_samples(right, &r);
                    Ok(Some(peak))
                }
            }
        }

        fn drop_all(&mut self) {
            self.drops += 1;
        }
    }

    #[test]
    fn smoothing_is_same_at_24_and_120_fps() {
        let rate = 48_000.0;
        let freq = 40.0 * rate / 2048.0;
        let tone = sine(freq, rate, 2048, 0.5);

        let run = |fps: u64| {
            let mut core = Core::new(FakeBackend::new("dev1"));
            core.backend.peak_value = 0.5;
            let t0 = Instant::now();
            // Exact step lengths for both 24 fps (1/24 s) and 120 fps (1/120 s).
            let step = Duration::from_nanos(1_000_000_000 / fps);
            let mut now = t0;

            core.backend
                .packets
                .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
            core.hear(now);
            assert!(core.is_open());

            // Rise for exact 1/24 s (~41.7 ms): 1 step at 24 fps, 5 steps at 120 fps.
            let mut rise = [0.0; 128];
            for _ in 0..(fps / 24) {
                now += step;
                core.backend
                    .packets
                    .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
                rise = core.hear(now);
            }

            // Fall for exact 5/24 s (~208.3 ms): 5 steps at 24 fps, 25 steps at 120 fps.
            let mut fall = [0.0; 128];
            let silence = vec![0.0; 2048];
            for _ in 0..(5 * fps / 24) {
                now += step;
                core.backend
                    .packets
                    .push_back(Ok((silence.clone(), silence.clone(), 0.0)));
                fall = core.hear(now);
            }
            (loudest(&rise[..64]).1, loudest(&fall[..64]).1)
        };

        let (rise24, fall24) = run(24);
        let (rise120, fall120) = run(120);
        assert!(
            (rise24 - rise120).abs() < 1e-3,
            "rise diverged: 24fps={rise24}, 120fps={rise120}"
        );
        assert!(
            (fall24 - fall120).abs() < 1e-3,
            "fall diverged: 24fps={fall24}, 120fps={fall120}"
        );
        assert!(rise24 > 0.7, "expected fast rise, got {rise24}");
        assert!(
            fall24 < rise24 * 0.45 && fall24 > rise24 * 0.25,
            "expected ~200 ms decay from {rise24}, got {fall24}"
        );
    }

    #[test]
    fn meter_rate_100ms_silence_and_5s_close() {
        let t0 = Instant::now();
        let mut core = Core::new(FakeBackend::new("dev1"));
        assert_eq!(core.backend.device_calls, 0);

        // Closed state: 60 calls over 1 second -> at most 4-5 meter polls (250 ms apart).
        for i in 0..60 {
            let levels = core.hear(t0 + Duration::from_millis(i * 16));
            assert_eq!(levels, [0.0; 128]);
        }
        assert!(!core.is_open());
        assert!(
            core.backend.peak_calls <= 5,
            "meter polled {} times in 1s",
            core.backend.peak_calls
        );

        // Peak above 0.0001 opens loopback.
        let t_open = t0 + Duration::from_millis(1200);
        core.backend.peak_value = 0.0002;
        let tone = sine(440.0, 48_000.0, 2048, 0.5);
        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        let _ = core.hear(t_open);
        assert!(core.is_open());

        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        let loud = core.hear(t_open + Duration::from_millis(30));
        assert!(loudest(&loud[..64]).1 > 0.5);

        // No packet for >100 ms -> old samples must be cleared so levels fall.
        let _ = core.hear(t_open + Duration::from_millis(200));
        let fallen = core.hear(t_open + Duration::from_millis(800));
        assert!(
            loudest(&fallen[..64]).1 < 0.1,
            "levels stayed high without packets: {}",
            loudest(&fallen[..64]).1
        );
        assert!(core.is_open());

        // After 5 s of silence -> closes capture and returns to meter.
        core.backend.peak_value = 0.0;
        let _ = core.hear(t_open + Duration::from_millis(5200));
        assert!(!core.is_open());
    }

    #[test]
    fn switches_default_device_and_recovers_from_invalidation() {
        let t0 = Instant::now();
        let mut core = Core::new(FakeBackend::new("dev1"));
        core.backend.peak_value = 0.5;
        let tone = sine(1_000.0, 48_000.0, 2048, 0.5);
        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        core.hear(t0);
        assert!(core.is_open());

        // Simulate AUDCLNT_E_DEVICE_INVALIDATED.
        core.backend
            .packets
            .push_back(Err(Error::from(AUDCLNT_E_DEVICE_INVALIDATED)));
        let _ = core.hear(t0 + Duration::from_millis(50));
        assert!(!core.is_open());
        assert!(core.backend.drops >= 1);

        // No busy retry before next 1 s check.
        let calls_before = core.backend.device_calls;
        let _ = core.hear(t0 + Duration::from_millis(200));
        assert_eq!(core.backend.device_calls, calls_before);

        // New default device appears; next check reopens it and hears audio.
        core.backend.device_id = "dev2".into();
        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        let _ = core.hear(t0 + Duration::from_millis(1100));
        assert!(core.is_open());

        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        let levels = core.hear(t0 + Duration::from_millis(1150));
        assert!(loudest(&levels[..64]).1 > 0.3);

        // Default device changes cleanly without error: checked once a second.
        core.backend.device_id = "dev3".into();
        let opens_before = core.backend.capture_opens;
        core.backend
            .packets
            .push_back(Ok((tone.clone(), tone.clone(), 0.5)));
        let _ = core.hear(t0 + Duration::from_millis(2200));
        assert!(core.backend.capture_opens > opens_before);
    }

    #[test]
    fn unsupported_format_stays_zero() {
        let t0 = Instant::now();
        let mut core = Core::new(FakeBackend::new("bad_fmt"));
        core.backend.peak_value = 0.5;
        core.backend.capture_supported = false;

        for i in 0..10 {
            let levels = core.hear(t0 + Duration::from_millis(i * 100));
            assert_eq!(levels, [0.0; 128]);
        }
        assert!(!core.is_open());
        // Should not spam open_capture on the same unsupported device.
        assert_eq!(core.backend.capture_opens, 1);
    }

    #[test]
    #[ignore]
    fn live_hears_quiet_tone_closes_after_silence_and_uses_little_cpu() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::Media::Audio::*;
        use windows::Win32::System::Com::*;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        fn cpu_secs() -> f64 {
            let (mut a, mut b, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            // SAFETY: Valid process handle and out pointers.
            let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
            let to_secs = |t: FILETIME| {
                ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7
            };
            to_secs(k) + to_secs(u)
        }

        // SAFETY: Test thread owns its COM lifetime.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(hr.is_ok(), "CoInitializeEx failed: {hr:?}");

        let result = (|| -> Result<()> {
            // SAFETY: COM is initialized on this thread.
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
            // SAFETY: Valid COM call on enumerator.
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
            // SAFETY: Activating a render client to play a quiet 0.001 (-60 dB) sine.
            let play: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
            // SAFETY: Getting mix format; freed via CoMem.
            let fmt = unsafe { play.GetMixFormat()? };
            let _fmt_guard = CoMem(fmt.cast());
            let (rate, ch) = parse_mix_format(fmt).expect("default device is not 32-bit float");
            // SAFETY: Initializing shared render stream with device mix format.
            unsafe {
                play.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 5_000_000, 0, fmt, None)?;
            }
            // SAFETY: Getting render client and buffer size after Initialize.
            let render: IAudioRenderClient = unsafe { play.GetService()? };
            let buf_frames = unsafe { play.GetBufferSize()? };
            unsafe { play.Start()? };

            let mut ear = Ear::new();
            assert!(!ear.0.is_open());

            let cpu0 = cpu_secs();
            let t0 = Instant::now();
            let freq = 19.0 * rate / 2048.0; // ~445 Hz exact FFT bin
            let mut sample_idx = 0u64;
            let mut opened = false;
            let mut max_level = 0.0f32;
            let mut captured_peak = 0.0f32;

            // Play amplitude 0.001 (-60 dB) for 2 seconds.
            while t0.elapsed() < Duration::from_secs(2) {
                // SAFETY: Standard WASAPI render loop with buffer size from GetBufferSize.
                unsafe {
                    let padding = play.GetCurrentPadding()?;
                    let room = buf_frames.saturating_sub(padding);
                    if room > 0 {
                        let ptr = render.GetBuffer(room)?;
                        let slice =
                            std::slice::from_raw_parts_mut(ptr.cast::<f32>(), room as usize * ch);
                        for frame in slice.chunks_mut(ch) {
                            let v = (sample_idx as f32 / rate * freq * TAU).sin() * 0.001;
                            sample_idx += 1;
                            frame.fill(v);
                        }
                        render.ReleaseBuffer(room, 0)?;
                    }
                }
                let levels = ear.hear(Instant::now());
                opened |= ear.0.is_open();
                captured_peak = captured_peak.max(ear.0.captured_peak());
                for &v in &levels {
                    max_level = max_level.max(v);
                }
                std::thread::sleep(Duration::from_millis(33));
            }

            // SAFETY: Stopping playback before waiting for silence close.
            unsafe { play.Stop()? };
            drop((render, play));

            // Wait up to 6 seconds of silence for Ear to close loopback capture.
            let t_stop = Instant::now();
            let mut closed = false;
            while t_stop.elapsed() < Duration::from_secs(6) {
                let _ = ear.hear(Instant::now());
                if !ear.0.is_open() {
                    closed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }

            let elapsed = t0.elapsed().as_secs_f64();
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1) as f64;
            let cpu_pct = (cpu_secs() - cpu0) / elapsed / cores * 100.0;
            println!(
                "opened={opened} closed={closed} captured_peak={captured_peak:.6} max_level={max_level:.6} cpu={cpu_pct:.3}%"
            );
            assert!(opened, "Ear did not open loopback on 0.001 sine");
            assert!(
                captured_peak > 0.0001,
                "Ear did not capture the 0.001 sine: peak={captured_peak}"
            );
            assert!(closed, "Ear did not close after 5 s of silence");
            assert!(cpu_pct < 0.3, "CPU too high: {cpu_pct:.3}%");
            Ok(())
        })();

        // SAFETY: Matches CoInitializeEx above.
        unsafe { CoUninitialize() };
        result.expect("live WASAPI test failed");
    }
}
