//! The few calls to the graphics card that everything else uses.
#![allow(unsafe_code)]

use super::math::{Matrix, Pixels, no_pixels};
use super::shader::Program;
use crate::cards;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HANDLE, HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{Error, Interface, Result};

/// Larger pictures than this are not made, whatever a wallpaper asks for.
pub const MAX_SIDE: u32 = 8192;
/// Pictures that a shader can read at once.
pub const SLOTS: usize = 12;

/// Every picture goes through here with all its points and numbers, and the standard library's own way
/// takes several times as long.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
    }

    fn write_u64(&mut self, x: u64) {
        let m = u128::from(self.0 ^ x ^ 0x2d35_8dcc_aa6c_78a5) * 0x9e37_79b9_7f4a_7c15;
        self.0 = m as u64 ^ (m >> 64) as u64;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub fn hash(x: impl Hash) -> u64 {
    let mut h = Quick::default();
    x.hash(&mut h);
    h.finish()
}

/// Turns the empty result of a call that said it worked into an error.
pub fn made<T>(x: Option<T>) -> Result<T> {
    x.ok_or_else(|| E_FAIL.into())
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub at: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub extra: [f32; 4],
    pub extra2: [f32; 4],
    pub normal: [f32; 4],
}

/// A picture that can be drawn on.
pub struct Target {
    pub texture: ID3D11Texture2D,
    pub paint: ID3D11RenderTargetView,
    pub view: ID3D11ShaderResourceView,
    pub w: u32,
    pub h: u32,
    pub samples: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    Off,
    Alpha,
    Add,
    /// Like `Add`, and the picture stays as see-through as it was.
    Light,
    /// Like `Alpha`, but behind what is there already.
    Under,
}

/// A picture for a shader to read.
#[derive(Clone)]
pub struct Input {
    pub slot: usize,
    pub view: ID3D11ShaderResourceView,
    /// Repeats at its edges otherwise.
    pub clamp: bool,
    /// Whole pixels instead of smooth steps between them.
    pub sharp: bool,
}

/// Triangles with their own order of points.
#[derive(Clone)]
pub struct Order {
    pub buffer: ID3D11Buffer,
    pub count: u32,
}

/// One draw with everything it needs.
pub struct Draw {
    pub program: Rc<Program>,
    numbers: [Vec<u8>; 2],
    inputs: Vec<Input>,
    vertices: Vec<Vertex>,
    order: Option<Order>,
    blend: Blend,
    /// Names the result: the same name means the same picture.
    pub name: u64,
}

pub enum Card {
    /// The one with this id, from DXGI.
    Id(LUID),
    Usual,
    /// Windows draws without a card. Slow, for tests.
    #[cfg(test)]
    Software,
    /// As DXGI counts them, to see how a weaker one does.
    #[cfg(test)]
    Number(u32),
}

struct Growing {
    buffer: ID3D11Buffer,
    room: usize,
}

struct Mixer {
    vs: ID3D11VertexShader,
    from_plain: ID3D11PixelShader,
    from_samples: ID3D11PixelShader,
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// Few points and many points: writing a large buffer anew for each small shape is slow.
    vertices: [RefCell<Growing>; 2],
    /// Points of quads, two triangles each.
    quads: RefCell<Growing>,
    blends: [ID3D11BlendState; 5],
    samplers: [ID3D11SamplerState; 4],
    /// The whole picture, and only inside a box.
    rasters: [ID3D11RasterizerState; 2],
    no_depth: ID3D11DepthStencilState,
    mixer: OnceCell<Mixer>,
    pub draws: Cell<usize>,
}

const FEW: usize = 4096;

fn bytes<T: Copy>(x: &[T]) -> &[u8] {
    // SAFETY: The only types used are made of f32 and u32 without gaps between them.
    unsafe { std::slice::from_raw_parts(x.as_ptr().cast(), size_of_val(x)) }
}

fn rect(p: Pixels) -> RECT {
    RECT {
        left: p[0],
        top: p[1],
        right: p[2],
        bottom: p[3],
    }
}

#[cfg(test)]
fn numbered(n: u32) -> Result<IDXGIAdapter> {
    // SAFETY: As above.
    unsafe { CreateDXGIFactory1::<IDXGIFactory4>()?.EnumAdapters(n) }
}

impl Gpu {
    pub fn new(card: Card) -> Result<Gpu> {
        let (adapter, kind) = match card {
            Card::Id(id) => (cards::adapter(id).ok(), D3D_DRIVER_TYPE_HARDWARE),
            Card::Usual => (None, D3D_DRIVER_TYPE_HARDWARE),
            #[cfg(test)]
            Card::Software => (None, D3D_DRIVER_TYPE_WARP),
            #[cfg(test)]
            Card::Number(n) => (Some(numbered(n)?), D3D_DRIVER_TYPE_HARDWARE),
        };
        let kind = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            kind
        };
        let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        if kind != D3D_DRIVER_TYPE_WARP {
            flags |= D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        }
        let (mut device, mut context) = (None, None);
        // SAFETY: All pointers are to locals that outlive the call.
        unsafe {
            D3D11CreateDevice(
                adapter.as_ref(),
                kind,
                HMODULE::default(),
                flags,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (device, context) = (made(device)?, made(context)?);
        Ok(Gpu {
            vertices: [
                RefCell::new(growing(
                    &device,
                    4 * size_of::<Vertex>(),
                    D3D11_BIND_VERTEX_BUFFER,
                )?),
                RefCell::new(growing(
                    &device,
                    4 * size_of::<Vertex>(),
                    D3D11_BIND_VERTEX_BUFFER,
                )?),
            ],
            quads: RefCell::new(quad_order(&device, &context, 1)?),
            blends: [
                blend_state(&device, Blend::Off)?,
                blend_state(&device, Blend::Alpha)?,
                blend_state(&device, Blend::Add)?,
                blend_state(&device, Blend::Light)?,
                blend_state(&device, Blend::Under)?,
            ],
            samplers: [
                sampler(&device, false, false)?,
                sampler(&device, false, true)?,
                sampler(&device, true, false)?,
                sampler(&device, true, true)?,
            ],
            rasters: [raster(&device, false)?, raster(&device, true)?],
            no_depth: no_depth(&device)?,
            mixer: OnceCell::new(),
            draws: Cell::new(0),
            device,
            context,
        })
    }

    /// A picture that shaders can read.
    pub fn texture(
        &self,
        desc: &D3D11_TEXTURE2D_DESC,
        px: Option<&D3D11_SUBRESOURCE_DATA>,
    ) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        let (mut texture, mut view) = (None, None);
        // SAFETY: The outputs are locals. `picture`, the only caller with pixels, has checked that
        // there are enough of them.
        unsafe {
            self.device
                .CreateTexture2D(desc, px.map(|p| p as *const _), Some(&mut texture))?;
            let texture = made(texture)?;
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok((texture, made(view)?))
        }
    }

    /// A picture to draw on, empty. With `samples` the edges of shapes come out smooth.
    pub fn target(&self, w: u32, h: u32, samples: u32, format: DXGI_FORMAT) -> Result<Target> {
        let desc = picture_desc((w, h), format, samples);
        let (texture, view) = self.texture(&desc, None)?;
        let target = Target {
            paint: self.paint(&texture)?,
            texture,
            view,
            w: desc.Width,
            h: desc.Height,
            samples: desc.SampleDesc.Count,
        };
        self.clear(&target, [0.; 4]);
        Ok(target)
    }

    /// The picture of a swap chain that is not on the screen at the moment.
    pub fn back(&self, chain: &IDXGISwapChain1) -> Result<Target> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut view = None;
        // SAFETY: The chain belongs to this device, and the outputs are locals.
        unsafe {
            let texture: ID3D11Texture2D = chain.GetBuffer(0)?;
            texture.GetDesc(&mut desc);
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Target {
                paint: self.paint(&texture)?,
                texture,
                view: made(view)?,
                w: desc.Width,
                h: desc.Height,
                samples: 1,
            })
        }
    }

    fn paint(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let mut paint = None;
        // SAFETY: The output is a local.
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut paint))?;
        }
        made(paint)
    }

    /// A fixed picture. `pitch` is the size of one row, or of one row of blocks, in bytes.
    pub fn picture(
        &self,
        px: &[u8],
        size: (u32, u32),
        format: DXGI_FORMAT,
        pitch: u32,
    ) -> Result<ID3D11ShaderResourceView> {
        let blocks = matches!(
            format,
            DXGI_FORMAT_BC1_UNORM | DXGI_FORMAT_BC2_UNORM | DXGI_FORMAT_BC3_UNORM
        );
        let rows = if blocks { size.1.div_ceil(4) } else { size.1 };
        if (px.len() as u64) < u64::from(pitch) * u64::from(rows) {
            return Err(E_INVALIDARG.into());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..picture_desc(size, format, 1)
        };
        let px = D3D11_SUBRESOURCE_DATA {
            pSysMem: px.as_ptr().cast(),
            SysMemPitch: pitch,
            SysMemSlicePitch: 0,
        };
        Ok(self.texture(&desc, Some(&px))?.1)
    }

    /// A picture that looks right at any size, because it brings smaller versions of itself. Four
    /// bytes for each pixel.
    pub fn shrinking(&self, px: &[u8], size: (u32, u32)) -> Result<ID3D11ShaderResourceView> {
        if (px.len() as u64) < u64::from(size.0) * u64::from(size.1) * 4 {
            return Err(E_INVALIDARG.into());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..picture_desc(size, DXGI_FORMAT_R8G8B8A8_UNORM, 1)
        };
        let (texture, view) = self.texture(&desc, None)?;
        // SAFETY: There are enough pixels for the largest version, and the call copies them.
        unsafe {
            let px = px.as_ptr().cast();
            self.context
                .UpdateSubresource(&texture, 0, None, px, size.0 * 4, 0);
            self.context.GenerateMips(&view);
        }
        Ok(view)
    }

    pub fn order(&self, points: &[u32]) -> Result<Order> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(points) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: points.as_ptr().cast(),
            ..Default::default()
        };
        let mut buffer = None;
        // SAFETY: The buffer is exactly as large as `points`.
        unsafe {
            self.device
                .CreateBuffer(&desc, Some(&data), Some(&mut buffer))?;
        }
        Ok(Order {
            buffer: made(buffer)?,
            count: points.len() as u32,
        })
    }

    /// Gathers a draw. `value` gives the numbers of a shader's input by its name, `seen` a name for
    /// what a picture holds at this point of the plan.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &self,
        program: &Rc<Program>,
        blend: Blend,
        vertices: Vec<Vertex>,
        order: Option<Order>,
        inputs: Vec<Input>,
        value: &dyn Fn(&str) -> Option<Vec<f32>>,
        seen: &dyn Fn(&ID3D11ShaderResourceView) -> u64,
    ) -> Draw {
        let mut h = Quick::default();
        (Rc::as_ptr(program) as usize, blend).hash(&mut h);
        let numbers = [0, 1].map(|i| {
            let data = program.stages[i].fill(|name| {
                value(name).or_else(|| program.materials.get(name).map(|m| m.1.clone()))
            });
            data.hash(&mut h);
            data
        });
        bytes(&vertices).hash(&mut h);
        order
            .as_ref()
            .map(|o| o.buffer.as_raw() as usize)
            .hash(&mut h);
        let read = program.stages[0].slots | program.stages[1].slots;
        let inputs: Vec<Input> = inputs
            .into_iter()
            .filter(|t| t.slot < SLOTS && read >> t.slot & 1 == 1)
            .collect();
        for t in &inputs {
            (t.slot, seen(&t.view), t.clamp, t.sharp).hash(&mut h);
        }
        Draw {
            program: program.clone(),
            numbers,
            inputs,
            vertices,
            order,
            blend,
            name: h.finish(),
        }
    }

    pub fn draw(&self, d: &Draw, to: &Target, cut: Option<Pixels>) -> Result<()> {
        if d.vertices.is_empty() || cut.is_some_and(no_pixels) {
            return Ok(());
        }
        self.draws.set(self.draws.get() + 1);
        let (c, p) = (&self.context, &d.program);
        let count = match &d.order {
            Some(o) => o.count,
            None => (d.vertices.len() / 4 * 6) as u32,
        };
        self.send_vertices(&d.vertices)?;
        // SAFETY: Every object belongs to this device and lives until the draw is recorded, and the
        // slices are locals that the calls copy.
        unsafe {
            match &d.order {
                Some(o) => c.IASetIndexBuffer(&o.buffer, DXGI_FORMAT_R32_UINT, 0),
                None => {
                    let quads = d.vertices.len() / 4;
                    let mut q = self.quads.borrow_mut();
                    if q.room < quads {
                        *q = quad_order(&self.device, c, quads.next_power_of_two())?;
                    }
                    c.IASetIndexBuffer(&q.buffer, DXGI_FORMAT_R32_UINT, 0);
                }
            }
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetInputLayout(&p.layout);
            c.VSSetShader(&p.vs, None);
            c.PSSetShader(&p.ps, None);
            c.OMSetBlendState(&self.blends[d.blend as usize], None, u32::MAX);
            for (i, numbers) in d.numbers.iter().enumerate() {
                let Some(b) = &p.buffers[i] else { continue };
                write(c, b, numbers)?;
                let b = Some([Some(b.clone())]);
                if i == 0 {
                    c.VSSetConstantBuffers(0, b.as_ref().map(|b| &b[..]));
                } else {
                    c.PSSetConstantBuffers(0, b.as_ref().map(|b| &b[..]));
                }
            }
            self.aim(to, cut);
            let mut views = vec![None; SLOTS];
            let mut samplers = vec![Some(self.samplers[0].clone()); SLOTS];
            for t in &d.inputs {
                views[t.slot] = Some(t.view.clone());
                let kind = usize::from(t.sharp) * 2 + usize::from(t.clamp);
                samplers[t.slot] = Some(self.samplers[kind].clone());
            }
            c.PSSetShaderResources(0, Some(&views));
            c.VSSetShaderResources(0, Some(&views));
            c.PSSetSamplers(0, Some(&samplers));
            c.VSSetSamplers(0, Some(&samplers));
            c.DrawIndexed(count, 0, 0);
        }
        Ok(())
    }

    fn send_vertices(&self, v: &[Vertex]) -> Result<()> {
        let mut b = self.vertices[usize::from(v.len() > FEW)].borrow_mut();
        if b.room < size_of_val(v) {
            let room = v.len().next_power_of_two() * size_of::<Vertex>();
            *b = growing(&self.device, room, D3D11_BIND_VERTEX_BUFFER)?;
        }
        // SAFETY: The buffer has room for all of `v`.
        unsafe {
            write(&self.context, &b.buffer, bytes(v))?;
            self.context.IASetVertexBuffers(
                0,
                1,
                Some(&Some(b.buffer.clone())),
                Some(&(size_of::<Vertex>() as u32)),
                Some(&0),
            );
        }
        Ok(())
    }

    /// Points the card at a picture. Nothing may still read from that picture, so inputs go first.
    ///
    /// # Safety
    /// `to` has to belong to this device.
    unsafe fn aim(&self, to: &Target, cut: Option<Pixels>) {
        let c = &self.context;
        let view = D3D11_VIEWPORT {
            Width: to.w as f32,
            Height: to.h as f32,
            MaxDepth: 1.,
            ..Default::default()
        };
        // SAFETY: Plain state changes with locals.
        unsafe {
            c.PSSetShaderResources(0, Some(&vec![None; SLOTS]));
            c.VSSetShaderResources(0, Some(&vec![None; SLOTS]));
            c.OMSetRenderTargets(Some(&[Some(to.paint.clone())]), None);
            c.OMSetDepthStencilState(&self.no_depth, 0);
            c.RSSetViewports(Some(&[view]));
            c.RSSetState(&self.rasters[usize::from(cut.is_some())]);
            if let Some(cut) = cut {
                c.RSSetScissorRects(Some(&[rect(cut)]));
            }
        }
    }

    pub fn clear(&self, t: &Target, color: [f32; 4]) {
        // SAFETY: The target belongs to this device.
        unsafe { self.context.ClearRenderTargetView(&t.paint, &color) }
    }

    /// Copies pixels to the same place in another picture, all of them without `cut`.
    pub fn copy(&self, from: &Target, to: &Target, cut: Option<Pixels>) -> Result<()> {
        let (w, h) = (from.w.min(to.w) as i32, from.h.min(to.h) as i32);
        let c = cut.unwrap_or([0, 0, w, h]);
        let c = [c[0].max(0), c[1].max(0), c[2].min(w), c[3].min(h)];
        if no_pixels(c) {
            return Ok(());
        }
        if from.samples != to.samples {
            return self.mix(from, to, c);
        }
        // SAFETY: The box lies inside both pictures. Pictures with samples only copy as a whole.
        unsafe {
            if (from.w, from.h) == (to.w, to.h) && (cut.is_none() || from.samples > 1) {
                self.context.CopyResource(&to.texture, &from.texture);
            } else {
                let part = D3D11_BOX {
                    left: c[0] as u32,
                    top: c[1] as u32,
                    front: 0,
                    right: c[2] as u32,
                    bottom: c[3] as u32,
                    back: 1,
                };
                self.context.CopySubresourceRegion(
                    &to.texture,
                    0,
                    c[0] as u32,
                    c[1] as u32,
                    0,
                    &from.texture,
                    0,
                    Some(&part),
                );
            }
        }
        Ok(())
    }

    /// Between a picture with samples and a plain one. The card's own command always takes the whole
    /// picture, this takes only a part.
    fn mix(&self, from: &Target, to: &Target, cut: Pixels) -> Result<()> {
        let m = match self.mixer.get() {
            Some(m) => m,
            None => {
                let m = Mixer::new(&self.device)?;
                self.mixer.get_or_init(|| m)
            }
        };
        let c = &self.context;
        let ps = if from.samples > 1 {
            &m.from_samples
        } else {
            &m.from_plain
        };
        // SAFETY: All objects belong to this device. The shader makes its three points itself.
        unsafe {
            self.aim(to, Some(cut));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetInputLayout(None);
            c.VSSetShader(&m.vs, None);
            c.PSSetShader(ps, None);
            c.OMSetBlendState(&self.blends[0], None, u32::MAX);
            c.PSSetShaderResources(0, Some(&[Some(from.view.clone())]));
            c.Draw(3, 0);
        }
        Ok(())
    }

    /// The pixels of a picture without samples: blue, green, red, 255.
    pub fn read(&self, texture: &ID3D11Texture2D) -> Result<Vec<u8>> {
        self.read_with(texture, |_| 255)
    }

    /// The same, with what `alpha` makes of the fourth one.
    pub fn read_with(
        &self,
        texture: &ID3D11Texture2D,
        alpha: impl Fn(u8) -> u8,
    ) -> Result<Vec<u8>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: Fills in a local.
        unsafe { texture.GetDesc(&mut desc) };
        let blue_first = desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM;
        let (w, h) = (desc.Width as usize, desc.Height as usize);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut copy = None;
        let mut out = Vec::with_capacity(w * h * 4);
        // SAFETY: The copy has the same size, and each row that is read has at least `w` pixels.
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = made(copy)?;
            self.context.CopyResource(&copy, texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for y in 0..h {
                let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                for p in std::slice::from_raw_parts(row, w * 4).as_chunks::<4>().0 {
                    let [a, g, b, x] = *p;
                    out.extend(if blue_first {
                        [a, g, b, alpha(x)]
                    } else {
                        [b, g, a, alpha(x)]
                    });
                }
            }
            self.context.Unmap(&copy, 0);
        }
        Ok(out)
    }

    /// Swap chain on a surface that another process shows. With `over`, what lies behind the surface
    /// shines through.
    pub fn chain(&self, surface: HANDLE, w: u32, h: u32, over: bool) -> Result<IDXGISwapChain2> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: match over {
                true => DXGI_ALPHA_MODE_PREMULTIPLIED,
                false => DXGI_ALPHA_MODE_IGNORE,
            },
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };
        // SAFETY: The handle was made for this by DCompositionCreateSurfaceHandle.
        unsafe {
            let device: IDXGIDevice1 = self.device.cast()?;
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            let factory: IDXGIFactoryMedia = factory.cast()?;
            factory
                .CreateSwapChainForCompositionSurfaceHandle(
                    &self.device,
                    Some(surface),
                    &desc,
                    None,
                )?
                .cast()
        }
    }

    /// Hands everything so far to the card.
    #[cfg(test)]
    pub fn flush(&self) {
        // SAFETY: A plain call on a living object.
        unsafe { self.context.Flush() }
    }

    /// Bytes on the card that this process uses.
    #[cfg(test)]
    pub fn memory(&self) -> Result<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: Fills in a local.
        unsafe {
            let card: IDXGIAdapter3 = self.device.cast::<IDXGIDevice>()?.GetAdapter()?.cast()?;
            card.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)?;
        }
        Ok(info.CurrentUsage)
    }
}

fn growing(device: &ID3D11Device, room: usize, bind: D3D11_BIND_FLAG) -> Result<Growing> {
    Ok(Growing {
        buffer: changing(device, room, bind)?,
        room,
    })
}

/// A picture that can be read and drawn on, no larger than `MAX_SIDE`.
pub fn picture_desc((w, h): (u32, u32), format: DXGI_FORMAT, samples: u32) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w.clamp(1, MAX_SIDE),
        Height: h.clamp(1, MAX_SIDE),
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: samples.max(1),
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    }
}

/// A buffer that is written anew before each use.
pub fn changing(device: &ID3D11Device, size: usize, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: u32::try_from(size).map_err(|_| Error::from(E_INVALIDARG))?,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    // SAFETY: The descriptor and the output are locals.
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer))? };
    made(buffer)
}

/// # Safety
/// `b` has to be a buffer from `changing` with room for `data`.
unsafe fn write(c: &ID3D11DeviceContext, b: &ID3D11Buffer, data: &[u8]) -> Result<()> {
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: The caller promises the room; the memory is ours until Unmap.
    unsafe {
        c.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), map.pData.cast(), data.len());
        c.Unmap(b, 0);
    }
    Ok(())
}

fn quad_order(device: &ID3D11Device, c: &ID3D11DeviceContext, quads: usize) -> Result<Growing> {
    let points: Vec<u32> = (0..quads as u32)
        .flat_map(|q| [0, 1, 2, 2, 1, 3].map(|x| q * 4 + x))
        .collect();
    let buffer = changing(device, size_of_val(&points[..]), D3D11_BIND_INDEX_BUFFER)?;
    // SAFETY: The buffer was made as large as `points`.
    unsafe { write(c, &buffer, bytes(&points))? };
    Ok(Growing {
        buffer,
        room: quads,
    })
}

fn blend_state(device: &ID3D11Device, blend: Blend) -> Result<ID3D11BlendState> {
    let (from, onto) = match blend {
        Blend::Off | Blend::Alpha => (D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA),
        Blend::Add | Blend::Light => (D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_ONE),
        Blend::Under => (D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_ONE),
    };
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: (blend != Blend::Off).into(),
        SrcBlend: from,
        DestBlend: onto,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: match blend {
            Blend::Light => D3D11_BLEND_ZERO,
            Blend::Under => D3D11_BLEND_INV_DEST_ALPHA,
            _ => D3D11_BLEND_ONE,
        },
        DestBlendAlpha: onto,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut state = None;
    // SAFETY: The descriptor and the output are locals.
    unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
    made(state)
}

fn sampler(device: &ID3D11Device, sharp: bool, clamp: bool) -> Result<ID3D11SamplerState> {
    let edge = if clamp {
        D3D11_TEXTURE_ADDRESS_CLAMP
    } else {
        D3D11_TEXTURE_ADDRESS_WRAP
    };
    let desc = D3D11_SAMPLER_DESC {
        Filter: if sharp {
            D3D11_FILTER_MIN_MAG_MIP_POINT
        } else {
            D3D11_FILTER_MIN_MAG_MIP_LINEAR
        },
        AddressU: edge,
        AddressV: edge,
        AddressW: edge,
        MaxLOD: f32::MAX,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_ALWAYS,
        ..Default::default()
    };
    let mut state = None;
    // SAFETY: The descriptor and the output are locals.
    unsafe { device.CreateSamplerState(&desc, Some(&mut state))? };
    made(state)
}

fn raster(device: &ID3D11Device, cut: bool) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        ScissorEnable: cut.into(),
        MultisampleEnable: true.into(),
        ..Default::default()
    };
    let mut state = None;
    // SAFETY: The descriptor and the output are locals.
    unsafe { device.CreateRasterizerState(&desc, Some(&mut state))? };
    made(state)
}

fn no_depth(device: &ID3D11Device) -> Result<ID3D11DepthStencilState> {
    let mut state = None;
    // SAFETY: The descriptor and the output are locals.
    unsafe {
        device.CreateDepthStencilState(&D3D11_DEPTH_STENCIL_DESC::default(), Some(&mut state))?;
    }
    made(state)
}

impl Mixer {
    fn new(device: &ID3D11Device) -> Result<Mixer> {
        let code = include_str!("shaders/mix.hlsl");
        let compile = |entry, profile| {
            super::shader::compile(code, "mix.hlsl", entry, profile)
                .map_err(|e| Error::new(E_FAIL, e))
        };
        let vs = compile("corners", "vs_5_0")?;
        let (plain, samples) = (compile("plain", "ps_5_0")?, compile("samples", "ps_5_0")?);
        let (mut v, mut p, mut s) = (None, None, None);
        // SAFETY: The code comes straight from the compiler.
        unsafe {
            device.CreateVertexShader(&vs, None, Some(&mut v))?;
            device.CreatePixelShader(&plain, None, Some(&mut p))?;
            device.CreatePixelShader(&samples, None, Some(&mut s))?;
        }
        Ok(Mixer {
            vs: made(v)?,
            from_plain: made(p)?,
            from_samples: made(s)?,
        })
    }
}

/// Measures how long the card works on each picture, without ever waiting for it.
pub struct Timer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    running: VecDeque<Marks>,
    spare: Vec<Marks>,
}

/// One pair of time marks, and the clock they were taken with.
struct Marks {
    clock: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
}

impl Timer {
    pub fn new(gpu: &Gpu) -> Timer {
        Timer {
            device: gpu.device.clone(),
            context: gpu.context.clone(),
            running: VecDeque::new(),
            spare: Vec::new(),
        }
    }

    fn marks(&mut self) -> Result<Marks> {
        if let Some(m) = self.spare.pop() {
            return Ok(m);
        }
        let query = |kind| {
            let desc = D3D11_QUERY_DESC {
                Query: kind,
                MiscFlags: 0,
            };
            let mut q = None;
            // SAFETY: The descriptor and the output are locals.
            unsafe { self.device.CreateQuery(&desc, Some(&mut q))? };
            made(q)
        };
        Ok(Marks {
            clock: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: query(D3D11_QUERY_TIMESTAMP)?,
            end: query(D3D11_QUERY_TIMESTAMP)?,
        })
    }

    /// Measures what `draw` sends to the card.
    pub fn measure<T>(&mut self, draw: impl FnOnce() -> T) -> T {
        // A card that is far behind would pile them up.
        let marks = (self.running.len() < 8)
            .then(|| self.marks().ok())
            .flatten();
        let Some(m) = marks else { return draw() };
        // SAFETY: Queries of this device, each begun and ended once.
        unsafe {
            self.context.Begin(&m.clock);
            self.context.End(&m.start);
        }
        let result = draw();
        // SAFETY: As above.
        unsafe {
            self.context.End(&m.end);
            self.context.End(&m.clock);
        }
        self.running.push_back(m);
        result
    }

    /// The time of the oldest picture that is finished.
    pub fn next(&mut self) -> Option<Duration> {
        loop {
            let m = self.running.front()?;
            let mut clock = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
            let (mut start, mut end) = (0u64, 0u64);
            let ready = self.get(&m.clock, &mut clock)
                && self.get(&m.start, &mut start)
                && self.get(&m.end, &mut end);
            if !ready {
                return None;
            }
            self.spare.extend(self.running.pop_front());
            // The card changed its speed in between: the numbers say nothing.
            if !clock.Disjoint.as_bool() && clock.Frequency > 0 {
                let ticks = end.saturating_sub(start) as f64;
                return Some(Duration::from_secs_f64(ticks / clock.Frequency as f64));
            }
        }
    }

    fn get<T>(&self, q: &ID3D11Query, out: &mut T) -> bool {
        let size = size_of::<T>() as u32;
        let to: *mut c_void = (out as *mut T).cast();
        // SAFETY: `out` is as large as the answer. S_FALSE means not ready, and counts as an answer
        // for `ok()`, so the raw code is compared.
        unsafe {
            (Interface::vtable(&self.context).GetData)(
                self.context.as_raw(),
                q.as_raw(),
                to,
                size,
                D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
            )
            .0 == 0
        }
    }
}

pub fn flat(m: &Matrix) -> Vec<f32> {
    m.iter().flatten().copied().collect()
}
