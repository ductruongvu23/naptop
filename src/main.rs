#![deny(unsafe_code)]

mod coverage;
mod desktop;
mod player;
mod settings;
mod state;
mod text;
mod video;

use std::io::{self, Write};
use std::time::Instant;

#[allow(unsafe_code)]
fn harden_dll_search() {
    use windows::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };

    // SAFETY: Process-wide DLL search hardening before any delayed DLL loads.
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

#[allow(unsafe_code)]
mod try_run {
    use super::*;
    use crate::desktop::{icon_layer, monitors};
    use crate::player::{Player, WM_PLAYER};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Media::MediaFoundation::{
        MF_VERSION, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, KillTimer, MSG, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage,
        WINDOW_EX_STYLE, WINDOW_STYLE, WM_TIMER, WNDCLASSW,
    };
    use windows_core::{Result, w};

    struct RuntimeGuard;
    impl Drop for RuntimeGuard {
        fn drop(&mut self) {
            // SAFETY: Matches successful MFStartup and CoInitializeEx on this thread.
            unsafe {
                let _ = MFShutdown();
                CoUninitialize();
            }
        }
    }

    struct MessageWindow(HWND);
    impl Drop for MessageWindow {
        fn drop(&mut self) {
            // SAFETY: Destroying our own message-only window.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    unsafe extern "system" fn notify_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: Forwarding all messages to the default window procedure.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn create_notify_window() -> Result<MessageWindow> {
        // SAFETY: Retrieving the current executable module handle.
        let module = unsafe { GetModuleHandleW(None)? };
        let hinstance: HINSTANCE = module.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(notify_wnd_proc),
            hInstance: hinstance,
            lpszClassName: w!("NaptopTryNotify"),
            ..Default::default()
        };
        // SAFETY: Static class name and valid module handle.
        let _ = unsafe { RegisterClassW(&wc) };
        // SAFETY: Creating a message-only window to receive WM_PLAYER and WM_TIMER.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("NaptopTryNotify"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance),
                None,
            )?
        };
        Ok(MessageWindow(hwnd))
    }

    fn log_line(start: Instant, msg: &str) {
        println!("[{:06.3}s] {msg}", start.elapsed().as_secs_f64());
        let _ = io::stdout().flush();
    }

    pub fn run(video_path: &str) -> Result<()> {
        // SAFETY: Initializing MTA COM and Media Foundation on the thread that owns the players.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(err);
            }
        }
        let _guard = RuntimeGuard;

        let start = Instant::now();
        let Some(layer) = icon_layer() else {
            eprintln!("icon_layer() returned None");
            return Ok(());
        };
        let mons = monitors();
        log_line(
            start,
            &format!("layer={:?} monitors={}", layer.0, mons.len()),
        );
        for (i, m) in mons.iter().enumerate() {
            log_line(
                start,
                &format!(
                    "monitor[{i}] primary={} rect={:?} work={:?} id={}",
                    m.primary, m.rect, m.work, m.id
                ),
            );
        }

        let notify = create_notify_window()?;
        let mut players: Vec<Player> = Vec::with_capacity(mons.len());
        for m in &mons {
            players.push(Player::new(layer, m, notify.0)?);
        }

        log_line(start, &format!("phase=open path={video_path}"));
        for (i, p) in players.iter_mut().enumerate() {
            if let Err(err) = p.open(video_path, 0.0) {
                log_line(start, &format!("monitor[{i}] open failed: {err:?}"));
            }
        }

        const TIMER_PHASE: usize = 1;
        // SAFETY: Scheduling a 20-second phase timer on our message window.
        let _ = unsafe { SetTimer(Some(notify.0), TIMER_PHASE, 20_000, None) };

        let mut phase = 0u32;
        let mut saved_positions: Vec<f64> = vec![0.0; players.len()];
        let mut msg = MSG::default();

        // SAFETY: Standard Win32 message loop for our thread's message queue.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if msg.message == WM_PLAYER {
                for (i, p) in players.iter_mut().enumerate() {
                    if let Some(sig) = p.on_message(msg.wParam.0, msg.lParam.0) {
                        log_line(start, &format!("monitor[{i}] signal={sig:?}"));
                    }
                }
                continue;
            }
            if msg.message == WM_TIMER && msg.wParam.0 == TIMER_PHASE {
                phase += 1;
                match phase {
                    1 => {
                        for (i, p) in players.iter_mut().enumerate() {
                            let s = p.stats();
                            log_line(
                                start,
                                &format!(
                                    "monitor[{i}] phase=open shown={} skipped={} max_gap_ms={:.2}",
                                    s.shown, s.skipped, s.max_gap_ms
                                ),
                            );
                            saved_positions[i] = p.position();
                            p.close();
                        }
                        log_line(start, &format!("phase=close positions={saved_positions:?}"));
                    }
                    2 => {
                        log_line(
                            start,
                            &format!("phase=reopen positions={saved_positions:?}"),
                        );
                        for (i, p) in players.iter_mut().enumerate() {
                            if let Err(err) = p.open(video_path, saved_positions[i]) {
                                log_line(start, &format!("monitor[{i}] reopen failed: {err:?}"));
                            }
                        }
                    }
                    _ => {
                        for (i, p) in players.iter().enumerate() {
                            let s = p.stats();
                            log_line(
                                start,
                                &format!(
                                    "monitor[{i}] phase=reopen shown={} skipped={} max_gap_ms={:.2}",
                                    s.shown, s.skipped, s.max_gap_ms
                                ),
                            );
                        }
                        // SAFETY: Stopping our timer and exiting the message loop.
                        unsafe {
                            let _ = KillTimer(Some(notify.0), TIMER_PHASE);
                            PostQuitMessage(0);
                        }
                        log_line(start, "phase=exit");
                    }
                }
                continue;
            }
            // SAFETY: Dispatching standard window messages.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // Drop players explicitly before RuntimeGuard shuts down MF and COM.
        drop(players);
        Ok(())
    }
}

fn main() {
    harden_dll_search();

    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--try")
        && let Some(path) = args.next()
        && let Err(err) = try_run::run(&path)
    {
        eprintln!("--try failed: {err:?}");
        std::process::exit(1);
    }
}
