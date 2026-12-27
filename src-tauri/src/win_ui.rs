use crate::models::McpToolSchema;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;

    type HWND = isize;
    type HDC = isize;
    type HBITMAP = isize;
    type HGDIOBJ = isize;
    type HANDLE = isize;
    type BOOL = i32;
    type UINT = u32;
    type DWORD = u32;
    type LONG = i32;
    type WORD = u16;

    const TRUE: BOOL = 1;
    const SW_RESTORE: i32 = 9;
    const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
    const DWMWA_EXTENDED_FRAME_BOUNDS: DWORD = 9;
    const DWMWA_CLOAKED: DWORD = 14;
    const PW_RENDERFULLCONTENT: UINT = 0x00000002;
    const SRCCOPY: DWORD = 0x00CC0020;
    const DIB_RGB_COLORS: UINT = 0;
    const BI_RGB: DWORD = 0;

    const INPUT_MOUSE: DWORD = 0;
    const INPUT_KEYBOARD: DWORD = 1;

    const MOUSEEVENTF_LEFTDOWN: DWORD = 0x0002;
    const MOUSEEVENTF_LEFTUP: DWORD = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: DWORD = 0x0008;
    const MOUSEEVENTF_RIGHTUP: DWORD = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: DWORD = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: DWORD = 0x0040;
    const MOUSEEVENTF_WHEEL: DWORD = 0x0800;

    const KEYEVENTF_EXTENDEDKEY: DWORD = 0x0001;
    const KEYEVENTF_KEYUP: DWORD = 0x0002;
    const KEYEVENTF_UNICODE: DWORD = 0x0004;
    const MAPVK_VK_TO_VSC: UINT = 0;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Rect {
        pub left: LONG,
        pub top: LONG,
        pub right: LONG,
        pub bottom: LONG,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Point {
        pub x: LONG,
        pub y: LONG,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct BitmapInfoHeader {
        pub bi_size: DWORD,
        pub bi_width: LONG,
        pub bi_height: LONG,
        pub bi_planes: WORD,
        pub bi_bit_count: WORD,
        pub bi_compression: DWORD,
        pub bi_size_image: DWORD,
        pub bi_x_pels_per_meter: LONG,
        pub bi_y_pels_per_meter: LONG,
        pub bi_clr_used: DWORD,
        pub bi_clr_important: DWORD,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct BitmapInfo {
        pub bmi_header: BitmapInfoHeader,
        pub bmi_colors: [u32; 1],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MouseInput {
        pub dx: LONG,
        pub dy: LONG,
        pub mouse_data: DWORD,
        pub dw_flags: DWORD,
        pub time: DWORD,
        pub dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct KeybdInput {
        pub w_vk: WORD,
        pub w_scan: WORD,
        pub dw_flags: DWORD,
        pub time: DWORD,
        pub dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) union InputUnion {
        pub mi: MouseInput,
        pub ki: KeybdInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct Input {
        pub r#type: DWORD,
        pub u: InputUnion,
    }

    type WndEnumProc = unsafe extern "system" fn(HWND, isize) -> BOOL;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(lp_enum_func: WndEnumProc, l_param: isize) -> BOOL;
        fn IsWindowVisible(hwnd: HWND) -> BOOL;
        fn IsWindow(hwnd: HWND) -> BOOL;
        fn IsIconic(hwnd: HWND) -> BOOL;
        fn GetWindowTextLengthW(hwnd: HWND) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut DWORD) -> DWORD;
        fn GetWindowRect(hwnd: HWND, lp_rect: *mut Rect) -> BOOL;
        fn GetClientRect(hwnd: HWND, lp_rect: *mut Rect) -> BOOL;
        fn ClientToScreen(hwnd: HWND, lp_point: *mut Point) -> BOOL;
        fn GetForegroundWindow() -> HWND;
        fn SetForegroundWindow(hwnd: HWND) -> BOOL;
        fn BringWindowToTop(hwnd: HWND) -> BOOL;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> BOOL;
        fn AttachThreadInput(id_attach: DWORD, id_attach_to: DWORD, f_attach: BOOL) -> BOOL;
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: UINT) -> BOOL;
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
        fn SetCursorPos(x: i32, y: i32) -> BOOL;
        fn GetCursorPos(lp_point: *mut Point) -> BOOL;
        fn SendInput(c_inputs: UINT, p_inputs: *const Input, cb_size: i32) -> UINT;
        fn MapVirtualKeyW(u_code: UINT, u_map_type: UINT) -> UINT;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: HDC) -> HDC;
        fn DeleteDC(hdc: HDC) -> BOOL;
        fn CreateDIBSection(
            hdc: HDC,
            pbmi: *const BitmapInfo,
            usage: UINT,
            ppv_bits: *mut *mut c_void,
            h_section: HANDLE,
            offset: DWORD,
        ) -> HBITMAP;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn DeleteObject(ho: HGDIOBJ) -> BOOL;
        fn BitBlt(
            hdc: HDC,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: HDC,
            x1: i32,
            y1: i32,
            rop: DWORD,
        ) -> BOOL;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: HWND,
            dw_attribute: DWORD,
            pv_attribute: *mut c_void,
            cb_attribute: DWORD,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> DWORD;
        fn OpenProcess(dw_desired_access: DWORD, b_inherit_handle: BOOL, dw_process_id: DWORD) -> HANDLE;
        fn QueryFullProcessImageNameW(
            h_process: HANDLE,
            dw_flags: DWORD,
            lp_exe_name: *mut u16,
            lpdw_size: *mut DWORD,
        ) -> BOOL;
        fn CloseHandle(h_object: HANDLE) -> BOOL;
    }

    #[derive(Clone, Debug)]
    pub struct WindowRecord {
        pub hwnd: HWND,
        pub pid: u32,
        pub process_name: String,
        pub class_name: String,
        pub title: String,
        pub minimized: bool,
        pub focused: bool,
        pub raw_rect: Rect,
        pub visible_bounds: Rect,
        pub client_origin: Point,
        pub client_width: i32,
        pub client_height: i32,
    }

    impl WindowRecord {
        pub fn to_json(&self) -> Value {
            let bw = (self.visible_bounds.right - self.visible_bounds.left).max(0);
            let bh = (self.visible_bounds.bottom - self.visible_bounds.top).max(0);
            json!({
                "hwnd": format!("0x{:X}", self.hwnd as usize),
                "pid": self.pid,
                "processName": self.process_name,
                "className": self.class_name,
                "title": self.title,
                "minimized": self.minimized,
                "focused": self.focused,
                "bounds": {
                    "x": self.visible_bounds.left,
                    "y": self.visible_bounds.top,
                    "width": bw,
                    "height": bh
                },
                "clientSize": {
                    "width": self.client_width,
                    "height": self.client_height
                }
            })
        }
    }

    fn query_process_basename(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h == 0 {
                return String::new();
            }
            let mut buf = [0u16; 520];
            let mut len = buf.len() as DWORD;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            let _ = CloseHandle(h);
            if ok == 0 || len == 0 {
                return String::new();
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string()
        }
    }

    fn read_window_info(hwnd: HWND, fg_hwnd: HWND) -> Option<WindowRecord> {
        unsafe {
            if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 {
                return None;
            }
            let mut cloaked: u32 = 0;
            let hr_cloak = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                size_of::<u32>() as DWORD,
            );
            if hr_cloak == 0 && cloaked != 0 {
                return None;
            }

            let tlen = GetWindowTextLengthW(hwnd);
            let title = if tlen > 0 {
                let mut tbuf = vec![0u16; (tlen + 2) as usize];
                let copied = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tlen + 1);
                if copied > 0 {
                    String::from_utf16_lossy(&tbuf[..copied as usize])
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            let mut cbuf = [0u16; 256];
            let clen = GetClassNameW(hwnd, cbuf.as_mut_ptr(), 255);
            let class_name = if clen > 0 {
                String::from_utf16_lossy(&cbuf[..clen as usize])
            } else {
                String::new()
            };

            if title.trim().is_empty()
                || matches!(
                    class_name.as_str(),
                    "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                )
            {
                return None;
            }

            let minimized = IsIconic(hwnd) != 0;
            let mut raw_rect = Rect::default();
            if GetWindowRect(hwnd, &mut raw_rect) == 0 {
                return None;
            }
            let mut ext_rect = raw_rect;
            let hr_bounds = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut ext_rect as *mut Rect).cast::<c_void>(),
                size_of::<Rect>() as DWORD,
            );
            let visible_bounds = if hr_bounds == 0
                && (ext_rect.right - ext_rect.left) > 0
                && (ext_rect.bottom - ext_rect.top) > 0
            {
                ext_rect
            } else {
                raw_rect
            };

            if !minimized
                && ((visible_bounds.right - visible_bounds.left) < 16
                    || (visible_bounds.bottom - visible_bounds.top) < 16)
            {
                return None;
            }

            let mut client_rect = Rect::default();
            let _ = GetClientRect(hwnd, &mut client_rect);
            let mut client_origin = Point { x: 0, y: 0 };
            let _ = ClientToScreen(hwnd, &mut client_origin);

            let mut pid: DWORD = 0;
            let _ = GetWindowThreadProcessId(hwnd, &mut pid);
            let process_name = query_process_basename(pid);

            Some(WindowRecord {
                hwnd,
                pid,
                process_name,
                class_name,
                title,
                minimized,
                focused: hwnd == fg_hwnd,
                raw_rect,
                visible_bounds,
                client_origin,
                client_width: (client_rect.right - client_rect.left).max(0),
                client_height: (client_rect.bottom - client_rect.top).max(0),
            })
        }
    }

    unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: isize) -> BOOL {
        let out = &mut *(lparam as *mut (HWND, Vec<WindowRecord>));
        if let Some(rec) = read_window_info(hwnd, out.0) {
            out.1.push(rec);
        }
        TRUE
    }

    pub fn enumerate_visible_windows(include_minimized: bool, query: Option<&str>) -> Vec<WindowRecord> {
        let fg = unsafe { GetForegroundWindow() };
        let mut state: (HWND, Vec<WindowRecord>) = (fg, Vec::new());
        unsafe {
            let _ = EnumWindows(enum_windows_cb, (&mut state as *mut _) as isize);
        }
        let q_lower = query.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());

        state
            .1
            .into_iter()
            .filter(|w| include_minimized || !w.minimized)
            .filter(|w| {
                if let Some(q) = &q_lower {
                    w.title.to_ascii_lowercase().contains(q)
                        || w.process_name.to_ascii_lowercase().contains(q)
                        || w.class_name.to_ascii_lowercase().contains(q)
                } else {
                    true
                }
            })
            .collect()
    }

    fn parse_hwnd_arg(s: &str) -> Option<HWND> {
        let t = s.trim();
        if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            usize::from_str_radix(hex, 16).ok().map(|v| v as HWND)
        } else {
            t.parse::<usize>().ok().map(|v| v as HWND)
        }
    }

    pub fn resolve_target_window(args: &Value) -> Result<WindowRecord, String> {
        let hwnd_filter = args
            .get("hwnd")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let pid_filter = args.get("pid").and_then(|v| v.as_u64()).map(|n| n as u32);
        let proc_filter = args
            .get("process")
            .or_else(|| args.get("processName"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let title_filter = args
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase());

        if hwnd_filter.is_none()
            && pid_filter.is_none()
            && proc_filter.is_none()
            && title_filter.is_none()
        {
            return Err(
                "Target window selector required: pass at least one of 'hwnd', 'pid', 'process', or 'title' (call list_windows first to inspect active windows)".to_string(),
            );
        }

        if let Some(h_str) = hwnd_filter {
            let h = parse_hwnd_arg(h_str)
                .ok_or_else(|| format!("Invalid hwnd format '{}' (expected hex like '0x1234')", h_str))?;
            let fg = unsafe { GetForegroundWindow() };
            return read_window_info(h, fg)
                .ok_or_else(|| format!("Window {} is not visible or no longer exists", h_str));
        }

        let candidates: Vec<WindowRecord> = enumerate_visible_windows(true, None)
            .into_iter()
            .filter(|w| {
                if let Some(p) = pid_filter {
                    if w.pid != p {
                        return false;
                    }
                }
                if let Some(pf) = &proc_filter {
                    if !w.process_name.to_ascii_lowercase().contains(pf) {
                        return false;
                    }
                }
                if let Some(tf) = &title_filter {
                    if !w.title.to_lowercase().contains(tf) {
                        return false;
                    }
                }
                true
            })
            .collect();

        if candidates.is_empty() {
            return Err(format!(
                "No visible window matched selector (pid={:?}, process={:?}, title={:?}). Call list_windows to inspect available windows.",
                pid_filter, proc_filter, title_filter
            ));
        }

        // Prefer focused -> non-minimized -> largest visible pixel area
        let mut best = candidates;
        best.sort_by(|a, b| {
            let score = |w: &WindowRecord| -> i64 {
                let area = ((w.visible_bounds.right - w.visible_bounds.left).max(0) as i64)
                    * ((w.visible_bounds.bottom - w.visible_bounds.top).max(0) as i64);
                let focus_bonus = if w.focused { 1_000_000_000_000 } else { 0 };
                let vis_bonus = if !w.minimized { 100_000_000_000 } else { 0 };
                focus_bonus + vis_bonus + area
            };
            score(b).cmp(&score(a))
        });
        Ok(best.into_iter().next().unwrap())
    }

    pub fn focus_window_reliable(hwnd: HWND) -> WindowRecord {
        unsafe {
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                std::thread::sleep(std::time::Duration::from_millis(140));
            }
            let fg = GetForegroundWindow();
            if fg != hwnd {
                let cur_tid = GetCurrentThreadId();
                let fg_tid = if fg != 0 {
                    GetWindowThreadProcessId(fg, null_mut())
                } else {
                    0
                };
                let target_tid = GetWindowThreadProcessId(hwnd, null_mut());
                if fg_tid != 0 && fg_tid != cur_tid {
                    let _ = AttachThreadInput(cur_tid, fg_tid, TRUE);
                }
                if target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid {
                    let _ = AttachThreadInput(cur_tid, target_tid, TRUE);
                }
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                if target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid {
                    let _ = AttachThreadInput(cur_tid, target_tid, 0);
                }
                if fg_tid != 0 && fg_tid != cur_tid {
                    let _ = AttachThreadInput(cur_tid, fg_tid, 0);
                }

                // Fallback unlock tap if Windows foreground lock blocked initial switch
                if GetForegroundWindow() != hwnd {
                    let unlock_key = Input {
                        r#type: INPUT_KEYBOARD,
                        u: InputUnion {
                            ki: KeybdInput {
                                w_vk: 0x0E, // Unassigned VK unlocks foreground check harmlessly
                                w_scan: 0,
                                dw_flags: KEYEVENTF_KEYUP,
                                time: 0,
                                dw_extra_info: 0,
                            },
                        },
                    };
                    let _ = SendInput(1, &unlock_key, size_of::<Input>() as i32);
                    let _ = SetForegroundWindow(hwnd);
                }
                std::thread::sleep(std::time::Duration::from_millis(45));
            }
            let new_fg = GetForegroundWindow();
            read_window_info(hwnd, new_fg).unwrap_or_else(|| WindowRecord {
                hwnd,
                pid: 0,
                process_name: String::new(),
                class_name: String::new(),
                title: String::new(),
                minimized: false,
                focused: new_fg == hwnd,
                raw_rect: Rect::default(),
                visible_bounds: Rect::default(),
                client_origin: Point::default(),
                client_width: 0,
                client_height: 0,
            })
        }
    }

    fn alloc_top_down_dib(hdc_ref: HDC, w: i32, h: i32) -> Result<(HBITMAP, *mut u8), String> {
        unsafe {
            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: size_of::<BitmapInfoHeader>() as DWORD,
                    bi_width: w,
                    bi_height: -h, // top-down rows
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0],
            };
            let mut bits_ptr: *mut c_void = null_mut();
            let hbmp = CreateDIBSection(hdc_ref, &bmi, DIB_RGB_COLORS, &mut bits_ptr, 0, 0);
            if hbmp == 0 || bits_ptr.is_null() {
                return Err("CreateDIBSection failed".to_string());
            }
            Ok((hbmp, bits_ptr.cast::<u8>()))
        }
    }

    fn is_frame_all_blank(rgba: &[u8]) -> bool {
        if rgba.len() < 16 {
            return true;
        }
        let step = ((rgba.len() / 4) / 256).max(1) * 4;
        let mut non_black = 0usize;
        let mut idx = 0usize;
        while idx + 3 < rgba.len() {
            if rgba[idx] > 3 || rgba[idx + 1] > 3 || rgba[idx + 2] > 3 {
                non_black += 1;
                if non_black >= 3 {
                    return false;
                }
            }
            idx += step;
        }
        true
    }

    /// Captures a specific window into top-down RGBA8 bytes (`width`, `height`, `method`, `rgba`).
    /// Uses `PrintWindow(PW_RENDERFULLCONTENT)` first (captures DWM-composed Vulkan/D3D/OpenGL/WebView2
    /// surfaces even when partially occluded!), falling back to foreground screen `BitBlt` if needed.
    pub fn capture_window_rgba(
        mut win: WindowRecord,
        client_only: bool,
        restore_if_minimized: bool,
    ) -> Result<(WindowRecord, u32, u32, &'static str, Vec<u8>), String> {
        unsafe {
            if win.minimized {
                if !restore_if_minimized {
                    return Err(format!(
                        "Window '{}' ({}) is minimized; pass restoreIfMinimized=true to restore before capture",
                        win.title, win.process_name
                    ));
                }
                let _ = ShowWindow(win.hwnd, SW_RESTORE);
                std::thread::sleep(std::time::Duration::from_millis(160));
                let fg = GetForegroundWindow();
                win = read_window_info(win.hwnd, fg)
                    .ok_or_else(|| "Target window closed during restore".to_string())?;
            }

            let raw_w = (win.raw_rect.right - win.raw_rect.left).max(1);
            let raw_h = (win.raw_rect.bottom - win.raw_rect.top).max(1);
            if raw_w > 10_000 || raw_h > 10_000 {
                return Err(format!("Window dimensions {}x{} exceed capture safety bounds", raw_w, raw_h));
            }

            // Desired crop rectangle in screen coordinates
            let target_screen_rect = if client_only && win.client_width > 4 && win.client_height > 4 {
                Rect {
                    left: win.client_origin.x,
                    top: win.client_origin.y,
                    right: win.client_origin.x + win.client_width,
                    bottom: win.client_origin.y + win.client_height,
                }
            } else {
                win.visible_bounds
            };

            let crop_w = (target_screen_rect.right - target_screen_rect.left).max(1);
            let crop_h = (target_screen_rect.bottom - target_screen_rect.top).max(1);

            // Attempt 1: Offscreen DWM PrintWindow(PW_RENDERFULLCONTENT)
            let screen_dc = GetDC(0);
            if screen_dc == 0 {
                return Err("GetDC(0) failed".to_string());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc == 0 {
                let _ = ReleaseDC(0, screen_dc);
                return Err("CreateCompatibleDC failed".to_string());
            }

            let mut print_rgba: Option<Vec<u8>> = None;
            if let Ok((hbmp, bits_ptr)) = alloc_top_down_dib(screen_dc, raw_w, raw_h) {
                let old_obj = SelectObject(mem_dc, hbmp);
                let pw_ok = PrintWindow(win.hwnd, mem_dc, PW_RENDERFULLCONTENT);
                if pw_ok != 0 {
                    let off_x = (target_screen_rect.left - win.raw_rect.left).clamp(0, (raw_w - 1).max(0));
                    let off_y = (target_screen_rect.top - win.raw_rect.top).clamp(0, (raw_h - 1).max(0));
                    let actual_w = crop_w.min(raw_w - off_x).max(1);
                    let actual_h = crop_h.min(raw_h - off_y).max(1);

                    let src_slice =
                        std::slice::from_raw_parts(bits_ptr, (raw_w as usize) * (raw_h as usize) * 4);
                    let mut out = vec![0u8; (actual_w as usize) * (actual_h as usize) * 4];
                    for y in 0..(actual_h as usize) {
                        let sy = (off_y as usize) + y;
                        for x in 0..(actual_w as usize) {
                            let sx = (off_x as usize) + x;
                            let si = (sy * (raw_w as usize) + sx) * 4;
                            let di = (y * (actual_w as usize) + x) * 4;
                            out[di] = src_slice[si + 2];     // R
                            out[di + 1] = src_slice[si + 1]; // G
                            out[di + 2] = src_slice[si];     // B
                            out[di + 3] = 255;
                        }
                    }
                    if !is_frame_all_blank(&out) {
                        let _ = SelectObject(mem_dc, old_obj);
                        let _ = DeleteObject(hbmp);
                        let _ = DeleteDC(mem_dc);
                        let _ = ReleaseDC(0, screen_dc);
                        return Ok((
                            win,
                            actual_w as u32,
                            actual_h as u32,
                            "PrintWindow(PW_RENDERFULLCONTENT)",
                            out,
                        ));
                    }
                    print_rgba = Some(out);
                }
                let _ = SelectObject(mem_dc, old_obj);
                let _ = DeleteObject(hbmp);
            }

            // Attempt 2: Bring window to foreground and BitBlt exact visible rectangle from desktop DC
            win = focus_window_reliable(win.hwnd);
            std::thread::sleep(std::time::Duration::from_millis(65));
            let rect_now = if client_only && win.client_width > 4 && win.client_height > 4 {
                Rect {
                    left: win.client_origin.x,
                    top: win.client_origin.y,
                    right: win.client_origin.x + win.client_width,
                    bottom: win.client_origin.y + win.client_height,
                }
            } else {
                win.visible_bounds
            };
            let bw = (rect_now.right - rect_now.left).max(1);
            let bh = (rect_now.bottom - rect_now.top).max(1);

            let (hbmp2, bits2) = match alloc_top_down_dib(screen_dc, bw, bh) {
                Ok(v) => v,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    let _ = ReleaseDC(0, screen_dc);
                    return Err(e);
                }
            };
            let old2 = SelectObject(mem_dc, hbmp2);
            let blt_ok = BitBlt(
                mem_dc,
                0,
                0,
                bw,
                bh,
                screen_dc,
                rect_now.left,
                rect_now.top,
                SRCCOPY,
            );
            let res = if blt_ok != 0 {
                let src_slice = std::slice::from_raw_parts(bits2, (bw as usize) * (bh as usize) * 4);
                let mut out = vec![0u8; (bw as usize) * (bh as usize) * 4];
                for i in 0..((bw as usize) * (bh as usize)) {
                    let si = i * 4;
                    out[si] = src_slice[si + 2];
                    out[si + 1] = src_slice[si + 1];
                    out[si + 2] = src_slice[si];
                    out[si + 3] = 255;
                }
                Ok((win, bw as u32, bh as u32, "DesktopBitBltFallback", out))
            } else if let Some(fallback_buf) = print_rgba {
                Ok((
                    win,
                    crop_w as u32,
                    crop_h as u32,
                    "PrintWindow(BlankSurface)",
                    fallback_buf,
                ))
            } else {
                Err("Both PrintWindow and BitBlt failed to capture window".to_string())
            };

            let _ = SelectObject(mem_dc, old2);
            let _ = DeleteObject(hbmp2);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(0, screen_dc);
            res
        }
    }

    // RAII guard ensuring any held keys or mouse buttons are released even on early abort/error
    struct HeldInputGuard {
        held_keys: Vec<u16>,
        held_mouse_btns: HashSet<&'static str>,
    }

    impl HeldInputGuard {
        fn new() -> Self {
            Self {
                held_keys: Vec::new(),
                held_mouse_btns: HashSet::new(),
            }
        }

        fn release_all(&mut self) {
            for vk in self.held_keys.drain(..).rev() {
                let _ = send_vk_event(vk, true);
            }
            let btns: Vec<&'static str> = self.held_mouse_btns.drain().collect();
            for b in btns {
                let _ = send_mouse_button(b, true);
            }
        }
    }

    impl Drop for HeldInputGuard {
        fn drop(&mut self) {
            self.release_all();
        }
    }

    fn is_extended_vk(vk: u16) -> bool {
        matches!(
            vk,
            0x21..=0x28 // PageUp, PageDown, End, Home, Left, Up, Right, Down
                | 0x2D  // Insert
                | 0x2E  // Delete
                | 0x5B  // LWin
                | 0x5C  // RWin
                | 0xA3  // RCtrl
                | 0xA5  // RAlt
        )
    }

    pub(super) fn parse_single_vk(token: &str) -> Result<u16, String> {
        let t = token.trim();
        let lower = t.to_ascii_lowercase();
        if t.len() == 1 {
            let b = t.as_bytes()[0];
            if b.is_ascii_alphabetic() {
                return Ok(b.to_ascii_uppercase() as u16);
            }
            if b.is_ascii_digit() {
                return Ok(b as u16);
            }
        }
        let vk = match lower.as_str() {
            "space" | "spacebar" => 0x20,
            "enter" | "return" => 0x0D,
            "esc" | "escape" => 0x1B,
            "tab" => 0x09,
            "backspace" | "bksp" => 0x08,
            "delete" | "del" => 0x2E,
            "insert" | "ins" => 0x2D,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" | "pgup" => 0x21,
            "pagedown" | "pgdn" => 0x22,
            "left" | "arrowleft" => 0x25,
            "up" | "arrowup" => 0x26,
            "right" | "arrowright" => 0x27,
            "down" | "arrowdown" => 0x28,
            "shift" | "lshift" => 0x10,
            "rshift" => 0xA1,
            "ctrl" | "control" | "lctrl" => 0x11,
            "rctrl" => 0xA3,
            "alt" | "menu" | "lalt" => 0x12,
            "ralt" => 0xA5,
            "win" | "lwin" | "meta" => 0x5B,
            "f1" => 0x70,
            "f2" => 0x71,
            "f3" => 0x72,
            "f4" => 0x73,
            "f5" => 0x74,
            "f6" => 0x75,
            "f7" => 0x76,
            "f8" => 0x77,
            "f9" => 0x78,
            "f10" => 0x79,
            "f11" => 0x7A,
            "f12" => 0x7B,
            "minus" | "-" => 0xBD,
            "plus" | "equals" | "=" => 0xBB,
            "comma" | "," => 0xBC,
            "period" | "." => 0xBE,
            "slash" | "/" => 0xBF,
            "semicolon" | ";" => 0xBA,
            "quote" | "'" => 0xDE,
            "lbracket" | "[" => 0xDB,
            "rbracket" | "]" => 0xDD,
            "backslash" | "\\" => 0xDC,
            "backquote" | "`" => 0xC0,
            _ => return Err(format!("Unsupported key name '{}'", token)),
        };
        Ok(vk)
    }

    fn send_vk_event(vk: u16, key_up: bool) -> Result<(), String> {
        unsafe {
            // Populate BOTH virtual key (w_vk) and hardware scan code (w_scan) so Win32 apps,
            // WebView2, AND DirectInput / SDL / Godot game engines all receive the event.
            let scan = MapVirtualKeyW(vk as UINT, MAPVK_VK_TO_VSC) as WORD;
            let mut flags = if key_up { KEYEVENTF_KEYUP } else { 0 };
            if is_extended_vk(vk) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            let input = Input {
                r#type: INPUT_KEYBOARD,
                u: InputUnion {
                    ki: KeybdInput {
                        w_vk: vk,
                        w_scan: scan,
                        dw_flags: flags,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            };
            let sent = SendInput(1, &input, size_of::<Input>() as i32);
            if sent == 0 {
                return Err(format!("SendInput failed for key 0x{:X}", vk));
            }
            Ok(())
        }
    }

    fn send_unicode_text(text: &str) -> Result<(), String> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        if utf16.is_empty() {
            return Ok(());
        }
        let mut inputs = Vec::with_capacity(utf16.len() * 2);
        for code in utf16 {
            inputs.push(Input {
                r#type: INPUT_KEYBOARD,
                u: InputUnion {
                    ki: KeybdInput {
                        w_vk: 0,
                        w_scan: code,
                        dw_flags: KEYEVENTF_UNICODE,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            });
            inputs.push(Input {
                r#type: INPUT_KEYBOARD,
                u: InputUnion {
                    ki: KeybdInput {
                        w_vk: 0,
                        w_scan: code,
                        dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            });
        }
        unsafe {
            let sent = SendInput(
                inputs.len() as UINT,
                inputs.as_ptr(),
                size_of::<Input>() as i32,
            );
            if sent == 0 {
                return Err("SendInput unicode text failed".to_string());
            }
        }
        Ok(())
    }

    fn send_mouse_button(btn: &str, up: bool) -> Result<(), String> {
        let flag = match (btn, up) {
            ("right", false) => MOUSEEVENTF_RIGHTDOWN,
            ("right", true) => MOUSEEVENTF_RIGHTUP,
            ("middle", false) => MOUSEEVENTF_MIDDLEDOWN,
            ("middle", true) => MOUSEEVENTF_MIDDLEUP,
            (_, false) => MOUSEEVENTF_LEFTDOWN,
            (_, true) => MOUSEEVENTF_LEFTUP,
        };
        let input = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data: 0,
                    dw_flags: flag,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        unsafe {
            if SendInput(1, &input, size_of::<Input>() as i32) == 0 {
                return Err("SendInput mouse button failed".to_string());
            }
        }
        Ok(())
    }

    fn send_mouse_wheel(delta_y: i32) -> Result<(), String> {
        let input = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data: delta_y as u32,
                    dw_flags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        unsafe {
            if SendInput(1, &input, size_of::<Input>() as i32) == 0 {
                return Err("SendInput wheel failed".to_string());
            }
        }
        Ok(())
    }

    fn get_cursor_pos() -> Point {
        let mut pt = Point { x: 0, y: 0 };
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        pt
    }

    fn map_to_screen_xy(
        win: &WindowRecord,
        coord_space: &str,
        image_size: Option<(f64, f64)>,
        rx: f64,
        ry: f64,
    ) -> (i32, i32) {
        let use_client = coord_space != "window" && win.client_width > 4 && win.client_height > 4;
        let (origin_x, origin_y, ref_w, ref_h) = if use_client {
            (
                win.client_origin.x,
                win.client_origin.y,
                win.client_width as f64,
                win.client_height as f64,
            )
        } else {
            (
                win.visible_bounds.left,
                win.visible_bounds.top,
                (win.visible_bounds.right - win.visible_bounds.left).max(1) as f64,
                (win.visible_bounds.bottom - win.visible_bounds.top).max(1) as f64,
            )
        };

        let (local_x, local_y) = if coord_space == "normalized" {
            ((rx / 1000.0) * ref_w, (ry / 1000.0) * ref_h)
        } else if let Some((iw, ih)) = image_size {
            ((rx / iw.max(1.0)) * ref_w, (ry / ih.max(1.0)) * ref_h)
        } else {
            (rx, ry)
        };

        let sx = origin_x + (local_x.round() as i32).clamp(0, (ref_w as i32 - 1).max(0));
        let sy = origin_y + (local_y.round() as i32).clamp(0, (ref_h as i32 - 1).max(0));
        (sx, sy)
    }

    pub fn run_window_input_sequence(
        args: &Value,
        spill_dir: Option<&Path>,
    ) -> Result<Value, String> {
        let target = resolve_target_window(args)?;
        let steps_arr = args
            .get("steps")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "'steps' array is required for window_input_seq".to_string())?;
        if steps_arr.is_empty() || steps_arr.len() > 64 {
            return Err("'steps' must contain between 1 and 64 actions".to_string());
        }

        let coord_space = args
            .get("coordinateSpace")
            .and_then(|v| v.as_str())
            .unwrap_or("client");
        let image_size = args.get("imageSize").and_then(|v| {
            let w = v.get("width").and_then(|x| x.as_f64())?;
            let h = v.get("height").and_then(|x| x.as_f64())?;
            if w > 0.0 && h > 0.0 {
                Some((w, h))
            } else {
                None
            }
        });
        let abort_on_user_mouse = args
            .get("abortOnUserMouse")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let capture_after = args
            .get("captureAfter")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let client_only_default = coord_space != "window";
        let draw_grid_default = args
            .get("drawGrid")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let max_width = args
            .get("maxWidth")
            .and_then(|v| v.as_u64())
            .unwrap_or(1920)
            .clamp(256, 3840) as u32;

        let mut win = focus_window_reliable(target.hwnd);
        if unsafe { GetForegroundWindow() } != win.hwnd {
            return Err(format!(
                "Could not acquire foreground focus for window '{}' ({})",
                win.title, win.process_name
            ));
        }

        let mut guard = HeldInputGuard::new();
        let mut expected_cursor = get_cursor_pos();
        let mut total_wait_ms = 0u64;
        let mut executed_steps = 0usize;
        let mut saved_captures: Vec<Value> = Vec::new();

        for (idx, step) in steps_arr.iter().enumerate() {
            // Safety check 1: did the user switch away from the target window?
            let current_fg = unsafe { GetForegroundWindow() };
            if current_fg != win.hwnd {
                guard.release_all();
                return Err(format!(
                    "Sequence aborted at step {}: active window changed (focus left target '{}')",
                    idx + 1,
                    win.title
                ));
            }
            // Safety check 2: did the human user physically move the mouse > 65px?
            if abort_on_user_mouse {
                let actual = get_cursor_pos();
                let drift = ((actual.x - expected_cursor.x).abs())
                    .max((actual.y - expected_cursor.y).abs());
                if drift > 65 {
                    guard.release_all();
                    return Err(format!(
                        "Sequence aborted at step {}: human mouse movement detected (drift={}px)",
                        idx + 1,
                        drift
                    ));
                }
            }

            let act = step
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();

            match act {
                "wait" | "sleep" => {
                    let ms = step.get("ms").and_then(|v| v.as_u64()).unwrap_or(50).min(5_000);
                    if total_wait_ms + ms > 15_000 {
                        guard.release_all();
                        return Err("Total wait duration in window_input_seq exceeded 15000ms limit".to_string());
                    }
                    total_wait_ms += ms;
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    // Re-sample cursor after sleep so human movement during wait is caught on next step
                }
                "key_press" | "key" => {
                    let key_spec = step
                        .get("key")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("Step {} ('key_press') missing 'key'", idx + 1))?;
                    let hold_ms = step.get("holdMs").and_then(|v| v.as_u64()).unwrap_or(30).min(2_000);
                    let parts: Vec<&str> = if key_spec.len() > 1 && key_spec.contains('+') {
                        key_spec.split('+').collect()
                    } else {
                        vec![key_spec]
                    };
                    let mut vks = Vec::with_capacity(parts.len());
                    for p in parts {
                        vks.push(parse_single_vk(p)?);
                    }
                    for &vk in &vks {
                        send_vk_event(vk, false)?;
                    }
                    if hold_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(hold_ms));
                    }
                    for &vk in vks.iter().rev() {
                        send_vk_event(vk, true)?;
                    }
                }
                "key_down" => {
                    let key_spec = step
                        .get("key")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("Step {} ('key_down') missing 'key'", idx + 1))?;
                    let vk = parse_single_vk(key_spec)?;
                    send_vk_event(vk, false)?;
                    if !guard.held_keys.contains(&vk) {
                        guard.held_keys.push(vk);
                    }
                }
                "key_up" => {
                    let key_spec = step
                        .get("key")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("Step {} ('key_up') missing 'key'", idx + 1))?;
                    let vk = parse_single_vk(key_spec)?;
                    send_vk_event(vk, true)?;
                    guard.held_keys.retain(|&k| k != vk);
                }
                "type_text" | "text" => {
                    let text = step
                        .get("text")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("Step {} ('type_text') missing 'text'", idx + 1))?;
                    send_unicode_text(text)?;
                }
                "mouse_move" | "move" => {
                    let rx = step
                        .get("x")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('mouse_move') missing 'x'", idx + 1))?;
                    let ry = step
                        .get("y")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('mouse_move') missing 'y'", idx + 1))?;
                    let (sx, sy) = map_to_screen_xy(&win, coord_space, image_size, rx, ry);
                    unsafe {
                        let _ = SetCursorPos(sx, sy);
                    }
                    expected_cursor = Point { x: sx, y: sy };
                }
                "click" => {
                    if let (Some(rx), Some(ry)) = (
                        step.get("x").and_then(|v| v.as_f64()),
                        step.get("y").and_then(|v| v.as_f64()),
                    ) {
                        let (sx, sy) = map_to_screen_xy(&win, coord_space, image_size, rx, ry);
                        unsafe {
                            let _ = SetCursorPos(sx, sy);
                        }
                        expected_cursor = Point { x: sx, y: sy };
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    let btn = step.get("button").and_then(|v| v.as_str()).unwrap_or("left");
                    let count = step.get("count").and_then(|v| v.as_u64()).unwrap_or(1).clamp(1, 3);
                    let hold_ms = step.get("holdMs").and_then(|v| v.as_u64()).unwrap_or(24).min(1_000);
                    for c in 0..count {
                        send_mouse_button(btn, false)?;
                        if hold_ms > 0 {
                            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
                        }
                        send_mouse_button(btn, true)?;
                        if c + 1 < count {
                            std::thread::sleep(std::time::Duration::from_millis(45));
                        }
                    }
                }
                "drag" => {
                    let fx = step
                        .get("fromX")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('drag') missing 'fromX'", idx + 1))?;
                    let fy = step
                        .get("fromY")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('drag') missing 'fromY'", idx + 1))?;
                    let tx = step
                        .get("toX")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('drag') missing 'toX'", idx + 1))?;
                    let ty = step
                        .get("toY")
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("Step {} ('drag') missing 'toY'", idx + 1))?;
                    let btn: &'static str = match step.get("button").and_then(|v| v.as_str()).unwrap_or("left") {
                        "right" => "right",
                        "middle" => "middle",
                        _ => "left",
                    };
                    let dur_ms = step
                        .get("durationMs")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(180)
                        .clamp(30, 3_000);

                    let (sx0, sy0) = map_to_screen_xy(&win, coord_space, image_size, fx, fy);
                    let (sx1, sy1) = map_to_screen_xy(&win, coord_space, image_size, tx, ty);
                    unsafe {
                        let _ = SetCursorPos(sx0, sy0);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    send_mouse_button(btn, false)?;
                    guard.held_mouse_btns.insert(btn);

                    let segments = (dur_ms / 15).clamp(4, 60);
                    let step_sleep = (dur_ms / segments).max(5);
                    for s in 1..=segments {
                        let t = (s as f64) / (segments as f64);
                        let cx = (sx0 as f64 + (sx1 - sx0) as f64 * t).round() as i32;
                        let cy = (sy0 as f64 + (sy1 - sy0) as f64 * t).round() as i32;
                        unsafe {
                            let _ = SetCursorPos(cx, cy);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(step_sleep));
                    }
                    send_mouse_button(btn, true)?;
                    guard.held_mouse_btns.remove(btn);
                    expected_cursor = Point { x: sx1, y: sy1 };
                }
                "scroll" => {
                    if let (Some(rx), Some(ry)) = (
                        step.get("x").and_then(|v| v.as_f64()),
                        step.get("y").and_then(|v| v.as_f64()),
                    ) {
                        let (sx, sy) = map_to_screen_xy(&win, coord_space, image_size, rx, ry);
                        unsafe {
                            let _ = SetCursorPos(sx, sy);
                        }
                        expected_cursor = Point { x: sx, y: sy };
                    }
                    let delta_y = step.get("deltaY").and_then(|v| v.as_i64()).unwrap_or(-240) as i32;
                    send_mouse_wheel(delta_y)?;
                }
                "capture" => {
                    let label = step
                        .get("label")
                        .and_then(|v| v.as_str())
                        .unwrap_or("mid");
                    let co = step
                        .get("clientOnly")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(client_only_default);
                    let dg = step
                        .get("drawGrid")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(draw_grid_default);
                    let fg = unsafe { GetForegroundWindow() };
                    if let Some(refreshed) = read_window_info(win.hwnd, fg) {
                        win = refreshed;
                    }
                    let cap_meta = super::save_captured_window_png(
                        win.clone(),
                        co,
                        true,
                        dg,
                        max_width,
                        None,
                        spill_dir,
                        Some(label),
                    )?;
                    saved_captures.push(cap_meta);
                }
                other => {
                    guard.release_all();
                    return Err(format!(
                        "Unsupported step action '{}' at step {} (supported: wait, key_press, key_down, key_up, type_text, mouse_move, click, drag, scroll, capture)",
                        other,
                        idx + 1
                    ));
                }
            }
            executed_steps += 1;
        }

        // Release any still-held keys/buttons cleanly at sequence completion
        guard.release_all();

        if capture_after {
            let fg = unsafe { GetForegroundWindow() };
            if let Some(refreshed) = read_window_info(win.hwnd, fg) {
                win = refreshed;
            }
            let final_cap = super::save_captured_window_png(
                win.clone(),
                client_only_default,
                true,
                draw_grid_default,
                max_width,
                None,
                spill_dir,
                Some("final"),
            )?;
            saved_captures.push(final_cap);
        }

        let saved_paths: Vec<String> = saved_captures
            .iter()
            .filter_map(|c| c.get("savedPath").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .collect();

        Ok(json!({
            "ok": true,
            "executedSteps": executed_steps,
            "window": win.to_json(),
            "savedPaths": saved_paths,
            "captures": saved_captures
        }))
    }
}

// 3x5 pixel bitmap font for 0..=9 used by `drawGrid: true` coordinate ruler overlay
const DIGIT_FONT_3X5: [u16; 10] = [
    0b111_101_101_101_111, // 0
    0b010_110_010_010_111, // 1
    0b111_001_111_100_111, // 2
    0b111_001_111_001_111, // 3
    0b101_101_111_001_001, // 4
    0b111_100_111_001_111, // 5
    0b111_100_111_101_111, // 6
    0b111_001_001_010_010, // 7
    0b111_101_111_101_111, // 8
    0b111_101_111_001_111, // 9
];

fn blend_px(rgba: &mut [u8], w: u32, h: u32, x: i32, y: i32, r: u8, g: u8, b: u8, alpha: u8) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
    let a = alpha as u32;
    let inv = 255 - a;
    rgba[idx] = (((r as u32) * a + (rgba[idx] as u32) * inv) / 255) as u8;
    rgba[idx + 1] = (((g as u32) * a + (rgba[idx + 1] as u32) * inv) / 255) as u8;
    rgba[idx + 2] = (((b as u32) * a + (rgba[idx + 2] as u32) * inv) / 255) as u8;
}

fn draw_number_badge(rgba: &mut [u8], w: u32, h: u32, ox: i32, oy: i32, num: u32) {
    let text = num.to_string();
    let scale = 2i32;
    let char_w = 3 * scale + scale;
    let box_w = (text.len() as i32) * char_w + 4;
    let box_h = 5 * scale + 4;

    for py in 0..box_h {
        for px in 0..box_w {
            blend_px(rgba, w, h, ox + px, oy + py, 14, 20, 32, 205);
        }
    }
    for (ci, ch) in text.chars().enumerate() {
        let Some(d) = ch.to_digit(10) else {
            continue;
        };
        let mask = DIGIT_FONT_3X5[d as usize];
        let base_x = ox + 3 + (ci as i32) * char_w;
        let base_y = oy + 2;
        for row in 0..5 {
            for col in 0..3 {
                let bit = 14 - (row * 3 + col);
                if (mask >> bit) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            blend_px(
                                rgba,
                                w,
                                h,
                                base_x + (col as i32) * scale + sx,
                                base_y + (row as i32) * scale + sy,
                                92,
                                230,
                                255,
                                255,
                            );
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn overlay_coordinate_grid(rgba: &mut [u8], w: u32, h: u32) {
    let step = if w.max(h) >= 1600 { 200u32 } else { 100u32 };
    let mut gx = step;
    while gx < w {
        for y in 0..h {
            if (y / 4) % 2 == 0 {
                blend_px(rgba, w, h, gx as i32, y as i32, 56, 210, 255, 120);
            }
        }
        draw_number_badge(rgba, w, h, gx as i32 + 2, 2, gx);
        gx += step;
    }

    let mut gy = step;
    while gy < h {
        for x in 0..w {
            if (x / 4) % 2 == 0 {
                blend_px(rgba, w, h, x as i32, gy as i32, 56, 210, 255, 120);
            }
        }
        draw_number_badge(rgba, w, h, 2, gy as i32 + 2, gy);
        gy += step;
    }
}

pub(crate) fn downscale_rgba_bilinear(
    src: &[u8],
    sw: u32,
    sh: u32,
    max_width: u32,
) -> (u32, u32, Vec<u8>) {
    if sw <= max_width || max_width == 0 {
        return (sw, sh, src.to_vec());
    }
    let ratio = (max_width as f64) / (sw as f64);
    let dw = max_width.max(1);
    let dh = ((sh as f64) * ratio).round().max(1.0) as u32;
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 4];

    for dy in 0..dh {
        let fy = ((dy as f64 + 0.5) / ratio - 0.5).clamp(0.0, (sh - 1) as f64);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min((sh - 1) as usize);
        let wy = fy - (y0 as f64);

        for dx in 0..dw {
            let fx = ((dx as f64 + 0.5) / ratio - 0.5).clamp(0.0, (sw - 1) as f64);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min((sw - 1) as usize);
            let wx = fx - (x0 as f64);

            let i00 = (y0 * (sw as usize) + x0) * 4;
            let i10 = (y0 * (sw as usize) + x1) * 4;
            let i01 = (y1 * (sw as usize) + x0) * 4;
            let i11 = (y1 * (sw as usize) + x1) * 4;
            let di = ((dy as usize) * (dw as usize) + (dx as usize)) * 4;

            for c in 0..3 {
                let top = (src[i00 + c] as f64) * (1.0 - wx) + (src[i10 + c] as f64) * wx;
                let bot = (src[i01 + c] as f64) * (1.0 - wx) + (src[i11 + c] as f64) * wx;
                dst[di + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = 255;
        }
    }
    (dw, dh, dst)
}

fn encode_rgba_png_file(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create screenshot directory: {}", e))?;
    }
    let mut buf = Vec::with_capacity((width as usize) * (height as usize));
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header error: {}", e))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG encode error: {}", e))?;
    }
    let byte_len = buf.len();
    fs::write(path, &buf).map_err(|e| format!("Failed to write screenshot '{}': {}", path.display(), e))?;
    Ok(byte_len)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn save_captured_window_png(
    win: imp::WindowRecord,
    client_only: bool,
    restore_if_minimized: bool,
    draw_grid: bool,
    max_width: u32,
    explicit_save_path: Option<&str>,
    spill_dir: Option<&Path>,
    tag_suffix: Option<&str>,
) -> Result<Value, String> {
    let (updated_win, phys_w, phys_h, method, raw_rgba) =
        imp::capture_window_rgba(win, client_only, restore_if_minimized)?;
    let (img_w, img_h, mut scaled_rgba) = downscale_rgba_bilinear(&raw_rgba, phys_w, phys_h, max_width);
    if draw_grid {
        overlay_coordinate_grid(&mut scaled_rgba, img_w, img_h);
    }

    let out_path: PathBuf = match explicit_save_path.filter(|s| !s.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let dir = spill_dir
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| crate::config::app_data_dir().join("playground-artifacts"));
            let ts = Utc::now().timestamp_millis();
            let clean_tag = tag_suffix
                .unwrap_or("shot")
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>();
            dir.join(format!("win_capture_{}_{}.png", ts, clean_tag))
        }
    };

    let bytes_written = encode_rgba_png_file(&out_path, img_w, img_h, &scaled_rgba)?;
    let path_str = out_path.to_string_lossy().to_string();

    Ok(json!({
        "ok": true,
        "savedPath": path_str,
        "byteLength": bytes_written,
        "captureMethod": method,
        "clientOnly": client_only,
        "gridOverlay": draw_grid,
        "imageSize": {
            "width": img_w,
            "height": img_h
        },
        "sourcePixelSize": {
            "width": phys_w,
            "height": phys_h
        },
        "scaleFactor": (img_w as f64) / (phys_w.max(1) as f64),
        "window": updated_win.to_json()
    }))
}

pub fn builtin_window_tools() -> Vec<McpToolSchema> {
    vec![
        McpToolSchema {
            name: "list_windows".to_string(),
            description: "List visible top-level desktop windows (title, hwnd, pid, processName, physical DWM bounds, clientSize, minimized/focused state) for targeted window capture or UI/game verification.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Optional case-insensitive filter matching window title, processName (e.g. 'godot'), or className"
                    },
                    "includeMinimized": {
                        "type": "boolean",
                        "description": "Include taskbar-minimized windows (default true)"
                    }
                },
                "examples": [
                    { "query": "godot" }
                ]
            }),
        },
        McpToolSchema {
            name: "capture_window".to_string(),
            description: "Capture a targeted Windows desktop or game window (Godot Vulkan/OpenGL, Tauri WebView2, Electron, Win32) to a local PNG via DWM PrintWindow(PW_RENDERFULLCONTENT) without exposing unrelated desktop windows.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "hwnd": { "type": "string", "description": "Exact window handle from list_windows (e.g. '0x1204A2')" },
                    "pid": { "type": "number", "description": "Target process ID" },
                    "process": { "type": "string", "description": "Substring of executable name (e.g. 'godot', 'rogue-story')" },
                    "title": { "type": "string", "description": "Substring of window title" },
                    "clientOnly": {
                        "type": "boolean",
                        "description": "Crop to inner drawable client viewport excluding titlebar/borders (default false; recommended true for games so (0,0) aligns with canvas)"
                    },
                    "restoreIfMinimized": {
                        "type": "boolean",
                        "description": "Restore window automatically if minimized so DWM renders its surface (default true)"
                    },
                    "drawGrid": {
                        "type": "boolean",
                        "description": "Overlay a labeled 100px/200px coordinate ruler grid to assist visual click targeting (default false)"
                    },
                    "maxWidth": {
                        "type": "number",
                        "description": "Maximum output PNG width in pixels with proportional downscaling (default 1920)"
                    },
                    "savePath": {
                        "type": "string",
                        "description": "Optional explicit local .png file path; defaults to $GEMINI_WORKSPACE_DIR/sidecar-artifacts/"
                    }
                },
                "usageNotes": [
                    "Pass clientOnly=true for games/apps so (0,0) aligns with the inner drawable viewport; on Windows Desktop, inspect local screenshots multimodally by chaining core-net push_drive_file (localPath='{{cap.savedPath}}') -> Cloud drive:download_file_content -> Cloud view_file.",
                    "Enable drawGrid=true before clicking UI buttons to read exact pixel coordinates from the overlaid 100px/200px ruler."
                ],
                "examples": [
                    { "process": "godot", "clientOnly": true, "drawGrid": true }
                ]
            }),
        },
        McpToolSchema {
            name: "window_input_seq".to_string(),
            description: "Execute a millisecond-timed keyboard/mouse input sequence against a specific desktop or game window (SendInput with hardware scan codes + virtual keys, automatic key-up cleanup, human-mouse movement safety abort, and mid-sequence or post-sequence frame capture).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "hwnd": { "type": "string" },
                    "pid": { "type": "number" },
                    "process": { "type": "string", "description": "Substring of target process name (e.g. 'godot')" },
                    "title": { "type": "string", "description": "Substring of target window title" },
                    "coordinateSpace": {
                        "type": "string",
                        "enum": ["client", "window", "normalized"],
                        "description": "Coordinate system for mouse x/y: 'client' (default, inner viewport pixels), 'window' (full visible frame pixels), or 'normalized' (0..1000)"
                    },
                    "imageSize": {
                        "type": "object",
                        "description": "Optional { width, height } of the downscaled screenshot from which x/y coordinates were measured",
                        "properties": {
                            "width": { "type": "number" },
                            "height": { "type": "number" }
                        }
                    },
                    "abortOnUserMouse": {
                        "type": "boolean",
                        "description": "Abort sequence immediately if the human user physically moves the mouse >65px (default true)"
                    },
                    "captureAfter": {
                        "type": "boolean",
                        "description": "Automatically capture a final window PNG after sequence finishes (default true)"
                    },
                    "drawGrid": {
                        "type": "boolean",
                        "description": "Overlay coordinate ruler grid on captured frame(s) (default false)"
                    },
                    "maxWidth": { "type": "number" },
                    "steps": {
                        "type": "array",
                        "description": "Ordered actions: {action:'wait',ms:90} | {action:'key_press',key:'J',holdMs:30} | {action:'key_down',key:'D'} | {action:'key_up',key:'D'} | {action:'type_text',text:'hello'} | {action:'click',x:320,y:240,button:'left',count:1} | {action:'mouse_move',x:100,y:100} | {action:'drag',fromX:100,fromY:100,toX:300,toY:200,durationMs:180} | {action:'scroll',x:320,y:240,deltaY:-240} | {action:'capture',label:'slash_apex',clientOnly:true}",
                        "items": { "type": "object" }
                    }
                },
                "required": ["steps"],
                "usageNotes": [
                    "Briefly focuses the target window; automatically aborts and releases all held keys if focus is lost or the user physically moves the mouse >65px.",
                    "Insert {action:'capture', label:'...', clientOnly:true} mid-sequence to verify transient attack/animation frames."
                ],
                "examples": [
                    {
                        "process": "godot",
                        "coordinateSpace": "client",
                        "steps": [
                            { "action": "key_down", "key": "D" },
                            { "action": "wait", "ms": 150 },
                            { "action": "key_up", "key": "D" },
                            { "action": "key_press", "key": "J", "holdMs": 30 },
                            { "action": "wait", "ms": 80 },
                            { "action": "capture", "label": "attack_apex", "clientOnly": true }
                        ],
                        "captureAfter": true
                    }
                ]
            }),
        },
    ]
}

pub async fn execute_builtin_window(
    tool_name: &str,
    args: &Value,
    spill_dir: Option<&Path>,
) -> Result<Value, String> {
    #[cfg(not(windows))]
    {
        let _ = (tool_name, args, spill_dir);
        Err("core-window is only supported on Windows hosts".to_string())
    }

    #[cfg(windows)]
    {
        let args_c = args.clone();
        let spill_c = spill_dir.map(|p| p.to_path_buf());
        let tool_c = tool_name.to_string();

        tokio::task::spawn_blocking(move || match tool_c.as_str() {
            "list_windows" => {
                let include_min = args_c
                    .get("includeMinimized")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let query = args_c.get("query").and_then(|v| v.as_str());
                let list = imp::enumerate_visible_windows(include_min, query);
                let items: Vec<Value> = list.iter().map(|w| w.to_json()).collect();
                Ok(json!({
                    "count": items.len(),
                    "windows": items
                }))
            }
            "capture_window" => {
                let win = imp::resolve_target_window(&args_c)?;
                let client_only = args_c
                    .get("clientOnly")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let restore_min = args_c
                    .get("restoreIfMinimized")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let draw_grid = args_c
                    .get("drawGrid")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let max_width = args_c
                    .get("maxWidth")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1920)
                    .clamp(256, 3840) as u32;
                let save_path = args_c.get("savePath").and_then(|v| v.as_str());

                save_captured_window_png(
                    win,
                    client_only,
                    restore_min,
                    draw_grid,
                    max_width,
                    save_path,
                    spill_c.as_deref(),
                    Some("shot"),
                )
            }
            "window_input_seq" => imp::run_window_input_sequence(&args_c, spill_c.as_deref()),
            other => Err(format!("Unknown core-window tool '{}'", other)),
        })
        .await
        .map_err(|e| format!("core-window worker error: {}", e))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn test_win32_input_and_dib_abi_sizes() {
        assert_eq!(
            std::mem::size_of::<imp::BitmapInfoHeader>(),
            40,
            "BITMAPINFOHEADER must be 40 bytes"
        );
        let expected_input_sz = if cfg!(target_pointer_width = "64") { 40 } else { 28 };
        assert_eq!(
            std::mem::size_of::<imp::Input>(),
            expected_input_sz,
            "Win32 INPUT struct size must match SendInput cbSize contract"
        );
        assert_eq!(imp::parse_single_vk("Space").unwrap(), 0x20);
        assert_eq!(imp::parse_single_vk("j").unwrap(), b'J' as u16);
        assert_eq!(imp::parse_single_vk("F5").unwrap(), 0x74);
    }

    #[test]
    fn test_downscale_and_grid_overlay_png_encoding() {
        let sw = 400u32;
        let sh = 200u32;
        let mut rgba = vec![40u8; (sw * sh * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let (dw, dh, mut scaled) = downscale_rgba_bilinear(&rgba, sw, sh, 200);
        assert_eq!((dw, dh), (200, 100));
        overlay_coordinate_grid(&mut scaled, dw, dh);

        let tmp = std::env::temp_dir().join(format!("gsc_win_ui_test_{}.png", std::process::id()));
        let bytes = encode_rgba_png_file(&tmp, dw, dh, &scaled).unwrap();
        assert!(bytes > 100);
        assert!(tmp.is_file());
        let _ = fs::remove_file(&tmp);
    }
}
