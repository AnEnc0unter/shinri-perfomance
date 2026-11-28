use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use winapi::shared::minwindef::{DWORD, LPARAM, LRESULT, UINT, WPARAM};
use winapi::shared::windef::{HBITMAP, HDC, HFONT, HWND, POINT, RECT, SIZE};
use winapi::um::handleapi::CloseHandle;
use winapi::um::libloaderapi::GetModuleHandleW;
use winapi::um::processthreadsapi::OpenProcess;
use winapi::um::psapi::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use winapi::um::synchapi::WaitForSingleObject;
use winapi::um::minwinbase::SYSTEMTIME;
use winapi::um::sysinfoapi::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use winapi::um::uxtheme::{CloseThemeData, DrawThemeTextEx, OpenThemeData, DTTOPTS, DTT_COMPOSITED, DTT_TEXTCOLOR};
use winapi::um::wingdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CLEARTYPE_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, FF_SWISS, FW_SEMIBOLD,
};
use winapi::um::winnt::{HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, SYNCHRONIZE};
use winapi::um::winuser::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetWindowRect,
    GetWindowThreadProcessId, KillTimer, PeekMessageW, PostQuitMessage, RegisterClassExW,
    SetTimer, ShowWindow, TranslateMessage, DT_LEFT, DT_SINGLELINE, DT_VCENTER, MSG, PM_REMOVE,
    SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, UpdateLayeredWindow, WM_DESTROY, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HUD_W: i32 = 300;
const HUD_H: i32 = 30;
const TIMER_ID: usize = 1;

#[derive(Clone, Default)]
struct HudInfo {
    vpn_active: bool,
    net_label: String,
    server_label: String,
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    unsafe {
        let h: HANDLE = OpenProcess(SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let res = WaitForSingleObject(h, 0);
        CloseHandle(h);
        res == 0x0000_0102
    }
}

fn query_proc_ws_mb(pid: u32) -> Option<f64> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = GetProcessMemoryInfo(h, &mut pmc, pmc.cb);
        CloseHandle(h);
        if ok != 0 {
            Some(pmc.WorkingSetSize as f64 / (1024.0 * 1024.0))
        } else {
            None
        }
    }
}

fn query_sys_ram_pct() -> u32 {
    unsafe {
        let mut st: MEMORYSTATUSEX = std::mem::zeroed();
        st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut st) != 0 {
            st.dwMemoryLoad
        } else {
            0
        }
    }
}

fn detect_net_state() -> (bool, String) {
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object { \"$($_.Name)|$($_.InterfaceDescription)\" }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Ok(o) = out {
        let txt = String::from_utf8_lossy(&o.stdout);
        for line in txt.lines() {
            let lo = line.to_ascii_lowercase();
            if lo.contains("happ")
                || lo.contains("xray")
                || lo.contains("wintun")
                || lo.contains("wireguard")
                || lo.contains("tun")
            {
                return (true, "VPN".to_string());
            }
        }
        for line in txt.lines() {
            let lo = line.to_ascii_lowercase();
            if lo.contains("virtualbox") || lo.contains("vmware") {
                return (true, "VNIC".to_string());
            }
        }
    }
    (false, "LAN".to_string())
}

fn read_latest_server_from_logs() -> String {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return String::new();
    };
    let dir = PathBuf::from(appdata).join("Shinri Trial").join("logs").join("game");
    let Ok(entries) = fs::read_dir(dir) else {
        return String::new();
    };
    let mut latest: Option<(std::time::SystemTime, PathBuf)> = None;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) == Some("log") {
            if let Ok(md) = ent.metadata() {
                if let Ok(mt) = md.modified() {
                    if latest.as_ref().map(|(t, _)| mt > *t).unwrap_or(true) {
                        latest = Some((mt, p));
                    }
                }
            }
        }
    }
    let Some((_, path)) = latest else {
        return String::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    let mut last_addr = String::new();
    for line in raw.lines().rev().take(200) {
        if let Some(pos) = line.find("Connected to ") {
            let rest = line[pos + "Connected to ".len()..].trim();
            if !rest.is_empty() {
                last_addr = rest.to_string();
                break;
            }
        }
    }
    last_addr
}

fn premul_pixel(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let a32 = a as u32;
    let rp = (r as u32 * a32 + 127) / 255;
    let gp = (g as u32 * a32 + 127) / 255;
    let bp = (b as u32 * a32 + 127) / 255;
    (a32 << 24) | (rp << 16) | (gp << 8) | bp
}

fn draw_pill(bits: *mut u32, w: i32, h: i32, vpn_active: bool) {
    let radius = 8.0_f32;
    let (dot_r, dot_g, dot_b) = if vpn_active {
        (251_u8, 191_u8, 36_u8)
    } else {
        (74_u8, 222_u8, 128_u8)
    };
    let (brd_r, brd_g, brd_b, brd_a) = if vpn_active {
        (245_u8, 158_u8, 11_u8, 150_u8)
    } else {
        (96_u8, 165_u8, 250_u8, 130_u8)
    };

    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let rx = (w as f32) * 0.5 - radius;
            let ry = (h as f32) * 0.5 - radius;
            let dx = (fx - (w as f32) * 0.5).abs() - rx;
            let dy = (fy - (h as f32) * 0.5).abs() - ry;
            let ox = dx.max(0.0);
            let oy = dy.max(0.0);
            let dist = (ox * ox + oy * oy).sqrt() + dx.min(0.0).max(dy.min(0.0)) - radius;

            let mut px = 0_u32;
            if dist <= 0.0 {
                px = if dist > -1.2 {
                    premul_pixel(brd_r, brd_g, brd_b, brd_a)
                } else {
                    premul_pixel(12, 14, 20, 212)
                };
            }

            let ddx = fx - 14.0;
            let ddy = fy - (h as f32) * 0.5;
            if ddx * ddx + ddy * ddy <= 14.0 {
                px = premul_pixel(dot_r, dot_g, dot_b, 255);
            }

            unsafe {
                *bits.add((y * w + x) as usize) = px;
            }
        }
    }
}

fn render_hud_frame(hwnd: HWND, font: HFONT, x: i32, y: i32, text: &str, vpn_active: bool) {
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = HUD_W;
        bi.bmiHeader.biHeight = -HUD_H;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;

        let hdc_mem: HDC = CreateCompatibleDC(null_mut());
        let mut raw_bits: *mut winapi::ctypes::c_void = null_mut();
        let hbm: HBITMAP = CreateDIBSection(hdc_mem, &bi, DIB_RGB_COLORS, &mut raw_bits, null_mut(), 0);
        if hbm.is_null() || raw_bits.is_null() {
            if !hbm.is_null() {
                DeleteObject(hbm as _);
            }
            DeleteDC(hdc_mem);
            return;
        }

        draw_pill(raw_bits as *mut u32, HUD_W, HUD_H, vpn_active);

        let old_bm = SelectObject(hdc_mem, hbm as _);
        let old_f = SelectObject(hdc_mem, font as _);

        let cls = wide("TEXTSTYLE");
        let theme = OpenThemeData(hwnd, cls.as_ptr());
        let mut rc = RECT {
            left: 24,
            top: 0,
            right: HUD_W - 8,
            bottom: HUD_H,
        };
        let w_txt = wide(text);
        if !theme.is_null() {
            let mut opts: DTTOPTS = std::mem::zeroed();
            opts.dwSize = std::mem::size_of::<DTTOPTS>() as u32;
            opts.dwFlags = DTT_COMPOSITED | DTT_TEXTCOLOR;
            opts.crText = 0x00FA_F2EC;
            DrawThemeTextEx(
                theme,
                hdc_mem,
                0,
                0,
                w_txt.as_ptr(),
                (w_txt.len() - 1) as i32,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                &mut rc,
                &mut opts,
            );
            CloseThemeData(theme);
        }

        let mut pt_dst = POINT { x, y };
        let mut sz = SIZE {
            cx: HUD_W,
            cy: HUD_H,
        };
        let mut pt_src = POINT { x: 0, y: 0 };
        let mut blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA,
        };

        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &mut pt_dst,
            &mut sz,
            hdc_mem,
            &mut pt_src,
            0,
            &mut blend,
            ULW_ALPHA,
        );

        SelectObject(hdc_mem, old_f);
        SelectObject(hdc_mem, old_bm);
        DeleteObject(hbm as _);
        DeleteDC(hdc_mem);
    }
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_DESTROY => {
            unsafe {
                KillTimer(hwnd, TIMER_ID);
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn run_overlay(target_pid: u32) {
    let info = Arc::new(Mutex::new(HudInfo {
        vpn_active: false,
        net_label: "NET".to_string(),
        server_label: String::new(),
    }));

    let bg_info = Arc::clone(&info);
    std::thread::spawn(move || loop {
        let (vpn, net_lbl) = detect_net_state();
        let srv = read_latest_server_from_logs();
        if let Ok(mut guard) = bg_info.lock() {
            guard.vpn_active = vpn;
            guard.net_label = net_lbl;
            guard.server_label = srv;
        }
        std::thread::sleep(std::time::Duration::from_secs(4));
    });

    unsafe {
        let inst = GetModuleHandleW(null());
        let cls = wide("ShinriPerfGameHudWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(hud_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);

        let title = wide("Shinri Perf HUD");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            16,
            14,
            HUD_W,
            HUD_H,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }

        let face = wide("Segoe UI");
        let font = CreateFontW(
            -13,
            0,
            0,
            0,
            FW_SEMIBOLD,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            0,
            0,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_SWISS,
            face.as_ptr(),
        );

        SetTimer(hwnd, TIMER_ID, 800, None);

        let mut msg: MSG = std::mem::zeroed();
        let mut last_tick_alive = true;
        while last_tick_alive {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == winapi::um::winuser::WM_QUIT {
                    last_tick_alive = false;
                    break;
                }
                if msg.message == WM_TIMER {
                    if !is_pid_alive(target_pid) {
                        last_tick_alive = false;
                        break;
                    }
                    let fg = GetForegroundWindow();
                    let mut fg_pid: DWORD = 0;
                    if !fg.is_null() {
                        GetWindowThreadProcessId(fg, &mut fg_pid);
                    }
                    let show_now = target_pid == 0 || fg_pid == target_pid;
                    if show_now {
                        let mut rc: RECT = std::mem::zeroed();
                        if !fg.is_null() && GetWindowRect(fg, &mut rc) != 0 {
                            let ram_pct = query_sys_ram_pct();
                            let gmod_ws = query_proc_ws_mb(target_pid);
                            let mut st: SYSTEMTIME = std::mem::zeroed();
                            GetLocalTime(&mut st);
                            let snap = info.lock().map(|g| g.clone()).unwrap_or_default();
                            let mem_part = match gmod_ws {
                                Some(mb) if mb >= 1024.0 => format!("{:.1}GB", mb / 1024.0),
                                Some(mb) => format!("{:.0}MB", mb),
                                None => "GMod".to_string(),
                            };
                            let srv_short = snap
                                .server_label
                                .split(':')
                                .next()
                                .map(|ip| {
                                    let parts: Vec<&str> = ip.split('.').collect();
                                    if parts.len() == 4 {
                                        format!(".{}", parts[3])
                                    } else {
                                        String::new()
                                    }
                                })
                                .unwrap_or_default();
                            let line = format!(
                                "RAM {}% | {} | {}{} | {:02}:{:02}",
                                ram_pct, mem_part, snap.net_label, srv_short, st.wHour, st.wMinute
                            );
                            render_hud_frame(hwnd, font, rc.left + 16, rc.top + 14, &line, snap.vpn_active);
                            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        }
                    } else {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
        }

        DeleteObject(font as _);
    }
}
