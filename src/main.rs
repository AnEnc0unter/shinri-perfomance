#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod asar;
mod hud;
mod patcher;

use patcher::{TargetKind, TargetStatus};
use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use winapi::shared::guiddef::GUID;
use winapi::shared::minwindef::{BOOL, DWORD, HINSTANCE, LPARAM, LRESULT, UINT, WPARAM};
use winapi::shared::windef::{HBRUSH, HFONT, HICON, HWND, RECT};
use winapi::um::combaseapi::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL};
use winapi::um::dwmapi::DwmSetWindowAttribute;
use winapi::um::libloaderapi::GetModuleHandleW;
use winapi::um::objbase::COINIT_APARTMENTTHREADED;
use winapi::um::shobjidl::{IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS};
use winapi::um::shobjidl_core::SIGDN_FILESYSPATH;
use winapi::um::wingdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, RoundRect, SelectObject, SetBkColor,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH, FF_SWISS,
    FW_BOLD, FW_NORMAL, FW_SEMIBOLD, PS_SOLID, TRANSPARENT,
};
use winapi::um::winuser::{
    BeginPaint, CreateIconFromResourceEx, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    DrawTextW, EnableWindow, EndPaint, FillRect, GetClientRect, GetDlgItem, GetMessageW,
    GetWindowTextLengthW, GetWindowTextW, InvalidateRect, LoadCursorW, MessageBoxW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetFocus, SetProcessDPIAware,
    SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX,
    BS_OWNERDRAW, BST_CHECKED, COLOR_WINDOW, CS_HREDRAW, CS_VREDRAW, DRAWITEMSTRUCT, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, EM_SETSEL, EN_CHANGE, ES_AUTOHSCROLL, ES_MULTILINE, ES_READONLY,
    IDC_ARROW, LR_DEFAULTCOLOR, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MSG, ODS_DISABLED,
    ODS_SELECTED, SW_SHOW, WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_PAINT, WM_SETFONT, WM_SETICON, WNDCLASSEXW,
    WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use winapi::Interface;

const ID_PATH_EDIT: i32 = 101;
const ID_BTN_BROWSE: i32 = 102;
const ID_STATUS_LBL: i32 = 103;
const ID_CHK_BACKUP: i32 = 104;
const ID_CHK_CLEAN: i32 = 105;
const ID_CHK_CLOSE: i32 = 106;
const ID_BTN_INSTALL: i32 = 107;
const ID_BTN_UNINSTALL: i32 = 108;
const ID_BTN_LAUNCH: i32 = 109;
const ID_LOG_EDIT: i32 = 110;

const COL_BG: u32 = 0x0013_0E0D;
const COL_CARD: u32 = 0x001E_1614;
const COL_INPUT: u32 = 0x0014_100E;
const COL_TEXT: u32 = 0x00EB_EFF4;
const COL_MUTED: u32 = 0x009B_A3AA;
const COL_GOLD: u32 = 0x00FA_A560;
const COL_GREEN: u32 = 0x0050_B93F;
const COL_RED: u32 = 0x0057_57EB;

struct AppState {
    font_title: HFONT,
    font_sub: HFONT,
    font_bold: HFONT,
    font_ui: HFONT,
    brush_bg: HBRUSH,
    brush_card: HBRUSH,
    brush_input: HBRUSH,
    status: TargetStatus,
    status_color: u32,
    installed_ok: bool,
    logs: Vec<String>,
    suppress_change: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn make_font(size: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            0,
            0,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_SWISS,
            face.as_ptr(),
        )
    }
}

fn load_ico_handle() -> HICON {
    let bytes = include_bytes!("../assets/icon.ico");
    if bytes.len() < 22 {
        return null_mut();
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut best_idx = 0usize;
    let mut best_score = 0u32;
    for i in 0..count {
        let off = 6 + i * 16;
        if off + 16 > bytes.len() {
            break;
        }
        let w = if bytes[off] == 0 { 256 } else { bytes[off] as u32 };
        let h = if bytes[off + 1] == 0 { 256 } else { bytes[off + 1] as u32 };
        let score = if w <= 64 { w * h } else { 32 * 32 };
        if score >= best_score {
            best_score = score;
            best_idx = i;
        }
    }
    let off = 6 + best_idx * 16;
    if off + 16 > bytes.len() {
        return null_mut();
    }
    let img_size = u32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap()) as usize;
    let img_off = u32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap()) as usize;
    if img_off + img_size > bytes.len() {
        return null_mut();
    }
    unsafe {
        CreateIconFromResourceEx(
            bytes[img_off..img_off + img_size].as_ptr() as *mut u8,
            img_size as DWORD,
            1,
            0x0003_0000,
            48,
            48,
            LR_DEFAULTCOLOR,
        )
    }
}

fn get_edit_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        let ctrl = GetDlgItem(hwnd, id);
        let len = GetWindowTextLengthW(ctrl);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let read = GetWindowTextW(ctrl, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..read as usize])
    }
}

fn set_ctrl_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        let ctrl = GetDlgItem(hwnd, id);
        let w = wide(text);
        SetWindowTextW(ctrl, w.as_ptr());
    }
}

fn is_checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        let ctrl = GetDlgItem(hwnd, id);
        SendMessageW(ctrl, BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }
}

const CLSID_FILE_OPEN_DIALOG: GUID = GUID {
    Data1: 0xDC1C_5A9C,
    Data2: 0xE88A,
    Data3: 0x4DDE,
    Data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};

fn pick_folder_dialog(owner: HWND, initial: &str) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
        let mut dlg: *mut IFileOpenDialog = null_mut();
        let iid = IFileOpenDialog::uuidof();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_ALL,
            &iid,
            &mut dlg as *mut *mut IFileOpenDialog as *mut *mut winapi::ctypes::c_void,
        );
        if hr < 0 || dlg.is_null() {
            CoUninitialize();
            return None;
        }
        let mut opts = 0u32;
        (*dlg).GetOptions(&mut opts);
        (*dlg).SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let title = wide("Выберите корневую папку Shinri Hub (где лежит Shinri Hub.exe)");
        (*dlg).SetTitle(title.as_ptr());
        let _ = initial;
        let show_hr = (*dlg).Show(owner);
        let mut out = None;
        if show_hr >= 0 {
            let mut item = null_mut();
            if (*dlg).GetResult(&mut item) >= 0 && !item.is_null() {
                let mut psz = null_mut();
                if (*item).GetDisplayName(SIGDN_FILESYSPATH, &mut psz) >= 0 && !psz.is_null() {
                    let mut len = 0usize;
                    while *psz.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(psz, len);
                    out = Some(PathBuf::from(String::from_utf16_lossy(slice)));
                    CoTaskMemFree(psz as *mut _);
                }
                (*item).Release();
            }
        }
        (*dlg).Release();
        CoUninitialize();
        out
    }
}

fn refresh_ui_status(hwnd: HWND) {
    let raw = get_edit_text(hwnd, ID_PATH_EDIT);
    let root = PathBuf::from(raw.trim());
    let status = patcher::inspect_target(&root);

    let (msg, col, can_install, can_uninstall, install_txt) = match &status.kind {
        TargetKind::Empty => (
            "Папка не выбрана. Нажмите «Обзор…» и укажите корневую папку Shinri Hub.".to_string(),
            COL_GOLD,
            false,
            false,
            "Установить мод",
        ),
        TargetKind::Invalid(err) => (err.clone(), COL_RED, false, false, "Установить мод"),
        TargetKind::Clean => (
            "Корневая папка подтверждена: найден оригинальный Shinri Hub. Можно устанавливать мод."
                .to_string(),
            COL_GREEN,
            true,
            false,
            "Установить мод",
        ),
        TargetKind::ModInstalled { has_backup } => (
            if *has_backup {
                "Мод уже установлен (бэкап app.asar.bak найден). Можно обновить или откатить."
                    .to_string()
            } else {
                "Мод уже установлен (бэкап app.asar.bak отсутствует).".to_string()
            },
            COL_GOLD,
            true,
            *has_backup,
            "Обновить мод",
        ),
    };

    let full_msg = if status.hub_running {
        format!("{msg} (Shinri Hub запущен — будет закрыт автоматически)")
    } else {
        msg
    };

    set_ctrl_text(hwnd, ID_STATUS_LBL, &full_msg);
    set_ctrl_text(hwnd, ID_BTN_INSTALL, install_txt);

    unsafe {
        EnableWindow(GetDlgItem(hwnd, ID_BTN_INSTALL), if can_install { 1 } else { 0 });
        EnableWindow(GetDlgItem(hwnd, ID_BTN_UNINSTALL), if can_uninstall { 1 } else { 0 });
    }

    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.status = status;
            st.status_color = col;
        }
    });

    unsafe {
        InvalidateRect(GetDlgItem(hwnd, ID_STATUS_LBL), null(), 1);
        InvalidateRect(GetDlgItem(hwnd, ID_BTN_INSTALL), null(), 1);
        InvalidateRect(GetDlgItem(hwnd, ID_BTN_UNINSTALL), null(), 1);
    }
}

fn push_logs(hwnd: HWND, lines: &[String]) {
    let text = lines.join("\r\n");
    set_ctrl_text(hwnd, ID_LOG_EDIT, &text);
    unsafe {
        let edit = GetDlgItem(hwnd, ID_LOG_EDIT);
        let len = GetWindowTextLengthW(edit) as WPARAM;
        SendMessageW(edit, EM_SETSEL as UINT, len, len as LPARAM);
    }
}

fn draw_owner_button(dis: &DRAWITEMSTRUCT, gold: bool) {
    unsafe {
        let hdc = dis.hDC;
        let rc = dis.rcItem;
        let disabled = (dis.itemState & ODS_DISABLED) != 0;
        let pressed = (dis.itemState & ODS_SELECTED) != 0;

        let (fill, border, txt_col) = if disabled {
            (0x0024_1F1D, 0x003A_3532, 0x0078_7470)
        } else if gold {
            if pressed {
                (0x005C_A8C8, COL_GOLD, 0x000A_121E)
            } else {
                (COL_GOLD, 0x00A6_E2F6, 0x0008_101C)
            }
        } else if pressed {
            (0x0038_302C, COL_GOLD, COL_TEXT)
        } else {
            (0x002B_2320, 0x0052_4944, COL_TEXT)
        };

        let bg = CreateSolidBrush(COL_BG);
        FillRect(hdc, &rc, bg);
        DeleteObject(bg as _);

        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID as i32, 1, border);
        let old_b = SelectObject(hdc, brush as _);
        let old_p = SelectObject(hdc, pen as _);
        RoundRect(hdc, rc.left, rc.top, rc.right - 1, rc.bottom - 1, 10, 10);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush as _);
        DeleteObject(pen as _);

        let len = GetWindowTextLengthW(dis.hwndItem);
        let mut buf = vec![0u16; (len + 1) as usize];
        GetWindowTextW(dis.hwndItem, buf.as_mut_ptr(), buf.len() as i32);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, txt_col);
        let mut trc = rc;
        DrawTextW(
            hdc,
            buf.as_ptr(),
            len,
            &mut trc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

fn create_child(
    parent: HWND,
    inst: HINSTANCE,
    cls: &str,
    text: &str,
    style: DWORD,
    ex_style: DWORD,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> HWND {
    let cls_w = wide(cls);
    let txt_w = wide(text);
    unsafe {
        let hw = CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            txt_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as isize as _,
            inst,
            null_mut(),
        );
        SendMessageW(hw, WM_SETFONT, font as WPARAM, 1);
        hw
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let inst = unsafe { GetModuleHandleW(null()) };
            let f_title = make_font(22, FW_BOLD);
            let f_sub = make_font(13, FW_NORMAL);
            let f_bold = make_font(14, FW_SEMIBOLD);
            let f_ui = make_font(13, FW_NORMAL);

            let detected = patcher::detect_hub_roots();
            let initial_path = detected
                .first()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            let mut logs = vec![
                "Укажите корневую папку Shinri Hub (там, где лежат Shinri Hub.exe и папка resources)."
                    .to_string(),
            ];
            if !initial_path.is_empty() {
                logs.push(format!("Автопоиск нашёл корневую папку: {initial_path}"));
            }
            if let Some(net_note) = patcher::probe_network_summary() {
                logs.push(format!("Аудит сети: {net_note}"));
            } else {
                logs.push("Аудит сети: VPN/TUN и виртуальные адаптеры не перехватывают трафик.".to_string());
            }

            STATE.with(|s| {
                *s.borrow_mut() = Some(AppState {
                    font_title: f_title,
                    font_sub: f_sub,
                    font_bold: f_bold,
                    font_ui: f_ui,
                    brush_bg: unsafe { CreateSolidBrush(COL_BG) },
                    brush_card: unsafe { CreateSolidBrush(COL_CARD) },
                    brush_input: unsafe { CreateSolidBrush(COL_INPUT) },
                    status: TargetStatus {
                        kind: TargetKind::Empty,
                        hub_running: false,
                    },
                    status_color: COL_GOLD,
                    installed_ok: false,
                    logs: logs.clone(),
                    suppress_change: true,
                });
            });

            create_child(
                hwnd,
                inst,
                "STATIC",
                "Shinri Performance — Оптимизация FPS, RAM и пинга",
                0,
                0,
                22,
                16,
                560,
                28,
                201,
                f_title,
            );
            create_child(
                hwnd,
                inst,
                "STATIC",
                "Лёгкий патч памяти Electron, многопоточного рендера и UDP-параметров для Shinri Hub / Trial.",
                0,
                0,
                22,
                46,
                570,
                20,
                202,
                f_sub,
            );

            create_child(
                hwnd,
                inst,
                "STATIC",
                "1. Укажите корневую папку Shinri Hub (где лежит Shinri Hub.exe):",
                0,
                0,
                34,
                84,
                532,
                20,
                203,
                f_bold,
            );

            create_child(
                hwnd,
                inst,
                "EDIT",
                &initial_path,
                ES_AUTOHSCROLL | WS_TABSTOP | WS_BORDER,
                0,
                34,
                110,
                420,
                30,
                ID_PATH_EDIT,
                f_ui,
            );
            create_child(
                hwnd,
                inst,
                "BUTTON",
                "Обзор…",
                BS_OWNERDRAW | WS_TABSTOP,
                0,
                464,
                110,
                104,
                30,
                ID_BTN_BROWSE,
                f_bold,
            );

            create_child(
                hwnd,
                inst,
                "STATIC",
                "",
                0,
                0,
                34,
                148,
                534,
                34,
                ID_STATUS_LBL,
                f_ui,
            );

            create_child(
                hwnd,
                inst,
                "STATIC",
                "2. Параметры установки:",
                0,
                0,
                34,
                202,
                532,
                20,
                204,
                f_bold,
            );

            let c1 = create_child(
                hwnd,
                inst,
                "BUTTON",
                "Создать бэкап для отката (resources\\app.asar.perf.bak, не трогает другие моды)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                0,
                34,
                228,
                532,
                22,
                ID_CHK_BACKUP,
                f_ui,
            );
            let c2 = create_child(
                hwnd,
                inst,
                "BUTTON",
                "Чистая установка (удалить прошлый конфиг shinri-perf.json)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                0,
                34,
                254,
                532,
                22,
                ID_CHK_CLEAN,
                f_ui,
            );
            let c3 = create_child(
                hwnd,
                inst,
                "BUTTON",
                "Автоматически закрывать Shinri Hub.exe перед установкой",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                0,
                34,
                280,
                532,
                22,
                ID_CHK_CLOSE,
                f_ui,
            );
            unsafe {
                SendMessageW(c1, BM_SETCHECK, BST_CHECKED as WPARAM, 0);
                let _ = c2;
                SendMessageW(c3, BM_SETCHECK, BST_CHECKED as WPARAM, 0);
            }

            create_child(
                hwnd,
                inst,
                "BUTTON",
                "Установить мод",
                BS_OWNERDRAW | WS_TABSTOP,
                0,
                22,
                322,
                200,
                38,
                ID_BTN_INSTALL,
                f_bold,
            );
            create_child(
                hwnd,
                inst,
                "BUTTON",
                "Удалить мод (откат)",
                BS_OWNERDRAW | WS_TABSTOP,
                0,
                232,
                322,
                174,
                38,
                ID_BTN_UNINSTALL,
                f_bold,
            );
            let launch_btn = create_child(
                hwnd,
                inst,
                "BUTTON",
                "Запустить Shinri Hub",
                BS_OWNERDRAW | WS_TABSTOP,
                0,
                416,
                322,
                164,
                38,
                ID_BTN_LAUNCH,
                f_bold,
            );
            unsafe { EnableWindow(launch_btn, 0) };

            create_child(
                hwnd,
                inst,
                "EDIT",
                "",
                ES_MULTILINE | ES_READONLY | WS_VSCROLL | WS_BORDER,
                0,
                22,
                374,
                558,
                114,
                ID_LOG_EDIT,
                f_ui,
            );

            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.suppress_change = false;
                }
            });

            refresh_ui_status(hwnd);
            push_logs(hwnd, &logs);
            0
        }
        WM_PAINT => {
            let mut ps = unsafe { std::mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut rc: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetClientRect(hwnd, &mut rc) };
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    unsafe {
                        FillRect(hdc, &rc, st.brush_bg);
                        let pen = CreatePen(PS_SOLID as i32, 1, 0x0038_312C);
                        let old_b = SelectObject(hdc, st.brush_card as _);
                        let old_p = SelectObject(hdc, pen as _);
                        RoundRect(hdc, 22, 74, 580, 186, 12, 12);
                        RoundRect(hdc, 22, 194, 580, 310, 12, 12);
                        SelectObject(hdc, old_b);
                        SelectObject(hdc, old_p);
                        DeleteObject(pen as _);
                    }
                }
            });
            unsafe { EndPaint(hwnd, &ps) };
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wp as _;
            let ctrl = lp as HWND;
            let mut out_brush: LRESULT = 0;
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    unsafe {
                        let id = winapi::um::winuser::GetDlgCtrlID(ctrl);
                        let is_top = id == 201 || id == 202;
                        let bg = if is_top {
                            COL_BG
                        } else if id == ID_LOG_EDIT {
                            COL_INPUT
                        } else {
                            COL_CARD
                        };
                        let col = if id == ID_STATUS_LBL {
                            st.status_color
                        } else if id == 202 {
                            COL_MUTED
                        } else if id == 203 || id == 204 {
                            COL_GOLD
                        } else {
                            COL_TEXT
                        };
                        SetBkColor(hdc, bg);
                        SetTextColor(hdc, col);
                        out_brush = if is_top {
                            st.brush_bg as LRESULT
                        } else if id == ID_LOG_EDIT {
                            st.brush_input as LRESULT
                        } else {
                            st.brush_card as LRESULT
                        };
                    }
                }
            });
            out_brush
        }
        WM_CTLCOLORBTN => {
            let hdc = wp as _;
            let mut out_brush: LRESULT = 0;
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    unsafe {
                        SetBkColor(hdc, COL_CARD);
                        SetTextColor(hdc, COL_TEXT);
                        out_brush = st.brush_card as LRESULT;
                    }
                }
            });
            out_brush
        }
        WM_CTLCOLOREDIT => {
            let hdc = wp as _;
            let mut out_brush: LRESULT = 0;
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    unsafe {
                        SetBkColor(hdc, COL_INPUT);
                        SetTextColor(hdc, COL_TEXT);
                        out_brush = st.brush_input as LRESULT;
                    }
                }
            });
            out_brush
        }
        WM_DRAWITEM => {
            let dis = unsafe { &*(lp as *const DRAWITEMSTRUCT) };
            if dis.CtlID == ID_BTN_INSTALL as u32 {
                draw_owner_button(dis, true);
                return 1;
            }
            if dis.CtlID == ID_BTN_BROWSE as u32
                || dis.CtlID == ID_BTN_UNINSTALL as u32
                || dis.CtlID == ID_BTN_LAUNCH as u32
            {
                draw_owner_button(dis, false);
                return 1;
            }
            0
        }
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            let code = ((wp >> 16) & 0xFFFF) as u16;
            if id == ID_PATH_EDIT && code == EN_CHANGE {
                let sup = STATE.with(|s| s.borrow().as_ref().map(|x| x.suppress_change).unwrap_or(false));
                if !sup {
                    refresh_ui_status(hwnd);
                }
                return 0;
            }
            if id == ID_BTN_BROWSE {
                let cur = get_edit_text(hwnd, ID_PATH_EDIT);
                if let Some(picked) = pick_folder_dialog(hwnd, cur.trim()) {
                    let s_path = picked.to_string_lossy().to_string();
                    set_ctrl_text(hwnd, ID_PATH_EDIT, &s_path);
                    refresh_ui_status(hwnd);
                }
                return 0;
            }
            if id == ID_BTN_INSTALL {
                let root = PathBuf::from(get_edit_text(hwnd, ID_PATH_EDIT).trim());
                let create_backup = is_checked(hwnd, ID_CHK_BACKUP);
                let clean_userdata = is_checked(hwnd, ID_CHK_CLEAN);
                let close_running = is_checked(hwnd, ID_CHK_CLOSE);
                let mut logs = Vec::new();
                let res = patcher::install_mod(
                    &root,
                    create_backup,
                    clean_userdata,
                    close_running,
                    &mut logs,
                );
                let ok = res.is_ok();
                if let Err(ref e) = res {
                    logs.push(format!("ОШИБКА: {e}"));
                }
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.logs = logs.clone();
                        st.installed_ok = ok;
                    }
                });
                push_logs(hwnd, &logs);
                refresh_ui_status(hwnd);
                unsafe {
                    EnableWindow(GetDlgItem(hwnd, ID_BTN_LAUNCH), if ok { 1 } else { 0 });
                    if let Err(e) = res {
                        let w_err = wide(&e);
                        let w_cap = wide("Ошибка установки");
                        MessageBoxW(hwnd, w_err.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONERROR);
                    } else {
                        let w_ok = wide("Мод Shinri Performance успешно установлен в Shinri Hub!");
                        let w_cap = wide("Установка завершена");
                        MessageBoxW(hwnd, w_ok.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONINFORMATION);
                    }
                }
                return 0;
            }
            if id == ID_BTN_UNINSTALL {
                let root = PathBuf::from(get_edit_text(hwnd, ID_PATH_EDIT).trim());
                let close_running = is_checked(hwnd, ID_CHK_CLOSE);
                let mut logs = Vec::new();
                let res = patcher::uninstall_mod(&root, close_running, &mut logs);
                if let Err(ref e) = res {
                    logs.push(format!("ОШИБКА: {e}"));
                }
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.logs = logs.clone();
                        st.installed_ok = false;
                    }
                });
                push_logs(hwnd, &logs);
                refresh_ui_status(hwnd);
                unsafe {
                    EnableWindow(GetDlgItem(hwnd, ID_BTN_LAUNCH), 0);
                    if let Err(e) = res {
                        let w_err = wide(&e);
                        let w_cap = wide("Ошибка отката");
                        MessageBoxW(hwnd, w_err.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONERROR);
                    } else {
                        let w_ok = wide("Оригинальный Shinri Hub восстановлен.");
                        let w_cap = wide("Удаление завершено");
                        MessageBoxW(hwnd, w_ok.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONINFORMATION);
                    }
                }
                return 0;
            }
            if id == ID_BTN_LAUNCH {
                let root = PathBuf::from(get_edit_text(hwnd, ID_PATH_EDIT).trim());
                if let Err(e) = patcher::launch_hub(&root) {
                    unsafe {
                        let w_err = wide(&e);
                        let w_cap = wide("Ошибка запуска");
                        MessageBoxW(hwnd, w_err.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONERROR);
                    }
                }
                return 0;
            }
            0
        }
        WM_DESTROY => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().take() {
                    unsafe {
                        DeleteObject(st.font_title as _);
                        DeleteObject(st.font_sub as _);
                        DeleteObject(st.font_bold as _);
                        DeleteObject(st.font_ui as _);
                        DeleteObject(st.brush_bg as _);
                        DeleteObject(st.brush_card as _);
                        DeleteObject(st.brush_input as _);
                    }
                }
            });
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--hud" {
        let pid: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
        hud::run_overlay(pid);
        return;
    }
    if args.len() >= 3 && (args[1] == "--install" || args[1] == "--uninstall") {
        let cmd = args[1].as_str();
        let root = PathBuf::from(&args[2]);
        let clean = args.iter().any(|a| a == "--clean");
        let mut logs = Vec::new();
        let res = if cmd == "--install" {
            patcher::install_mod(&root, true, clean, true, &mut logs)
        } else {
            patcher::uninstall_mod(&root, true, &mut logs)
        };
        for l in &logs {
            println!("{l}");
        }
        if let Err(e) = res {
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
        return;
    }
    unsafe {
        SetProcessDPIAware();
        let inst = GetModuleHandleW(null());
        let cls_name = wide("ShinriPerfomanceWnd");
        let ico = load_ico_handle();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: ico,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: ico,
        };
        RegisterClassExW(&wc);

        let title = wide("Shinri Performance — Оптимизация FPS, RAM и пинга");
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            240,
            160,
            616,
            540,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );

        let dark: BOOL = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            &dark as *const BOOL as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        if !ico.is_null() {
            SendMessageW(hwnd, WM_SETICON, 0, ico as LPARAM);
            SendMessageW(hwnd, WM_SETICON, 1, ico as LPARAM);
        }

        ShowWindow(hwnd, SW_SHOW);
        SetFocus(GetDlgItem(hwnd, ID_BTN_INSTALL));

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
