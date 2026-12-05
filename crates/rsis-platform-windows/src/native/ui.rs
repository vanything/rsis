use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Once;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET,
    DEFAULT_PITCH, DeleteObject, EndPaint, FF_DONTCARE, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, FillRect,
    GetStockObject, HBRUSH, HGDIOBJ, InvalidateRect, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PS_SOLID, RoundRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, WHITE_BRUSH,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PROGRESS_CLASSW,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileDialog, IShellItem,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CS_HREDRAW,
    CS_VREDRAW, CreateWindowExW, DI_NORMAL, DefWindowProcW, DestroyWindow, DispatchMessageW,
    DrawIconEx, ES_AUTOHSCROLL, ES_LEFT, GWLP_USERDATA, GetClientRect, GetDlgCtrlID,
    GetWindowLongPtrW, GetWindowTextW, HMENU, IDC_ARROW, IDI_APPLICATION, IMAGE_ICON, IsWindow,
    LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MSG, PM_REMOVE, PeekMessageW,
    PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_PAINT,
    WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE,
};
use windows::core::PCWSTR;

use rsis_platform::ui::{CheckItem, WizardCommand, WizardEvent, WizardPage, WizardSurface};

const ID_TITLE: i32 = 1001;
const ID_BODY: i32 = 1002;
const ID_PROGRESS: i32 = 1003;
const ID_DIRECTORY: i32 = 1004;
const ID_BROWSE: i32 = 1005;
const ID_SEPARATOR: i32 = 1006;
const ID_SIDEBAR_TITLE: i32 = 1007;
const ID_SIDEBAR_SUBTITLE: i32 = 1008;
const ID_LOCATION_LABEL: i32 = 1009;
const ID_COMPONENTS_LABEL: i32 = 1010;
const ID_SIDEBAR_LOGO: i32 = 1014;
const ID_HEADER_RULE: i32 = 1015;
const ID_LICENSE_TEXT: i32 = 1016;
const ID_LICENSE_ACCEPT: i32 = 1017;
const ID_PROGRESS_TEXT: i32 = 1018;
const ID_PROGRESS_DETAILS: i32 = 1019;
const ID_FINISH_GLYPH: i32 = 1020;
const ID_SPACE_HINT: i32 = 1021;
const ID_BACK: i32 = 1011;
const ID_NEXT: i32 = 1012;
const ID_CANCEL: i32 = 1013;
const RAIL_ICON_NAME: &[u16] = &[0x32, 0];
const CHECKBOX_BASE: i32 = 2000;

const CLIENT_WIDTH: i32 = 640;
const CLIENT_HEIGHT: i32 = 430;
const SIDEBAR_WIDTH: i32 = 180;
const CONTENT_LEFT: i32 = 204;
const CONTENT_RIGHT: i32 = CLIENT_WIDTH - 24;
const CONTENT_WIDTH: i32 = CONTENT_RIGHT - CONTENT_LEFT;
const BUTTON_WIDTH: i32 = 84;
const BUTTON_HEIGHT: i32 = 26;
const BUTTON_Y: i32 = 348;
const SEPARATOR_Y: i32 = 332;
const CHECK_START: i32 = 172;
const CHECK_SPACING: i32 = 24;
const MAX_VISIBLE_ITEMS: usize = 4;

const COLOR_SIDEBAR_TOP: (u8, u8, u8) = (9, 24, 42);
const COLOR_SIDEBAR_BOTTOM: (u8, u8, u8) = (17, 56, 94);
const COLOR_TITLE: (u8, u8, u8) = (15, 23, 42);
const COLOR_TEXT: (u8, u8, u8) = (71, 84, 103);
const COLOR_SUCCESS: (u8, u8, u8) = (22, 138, 76);
const COLOR_ERROR: (u8, u8, u8) = (185, 55, 55);
const COLOR_CANVAS: (u8, u8, u8) = (247, 250, 253);
const COLOR_FOOTER: (u8, u8, u8) = (242, 246, 251);
const COLOR_BORDER: (u8, u8, u8) = (226, 232, 240);
const COLOR_ACCENT: (u8, u8, u8) = (47, 107, 255);
const COLOR_TRACK: (u8, u8, u8) = (229, 235, 243);

struct Shared {
    events: RefCell<VecDeque<WizardEvent>>,
    checkbox_ids: RefCell<Vec<String>>,
    directory_pending: RefCell<bool>,
    license_required: Cell<bool>,
    next_button: Cell<isize>,
    progress_active: Cell<bool>,
    finish_success: Cell<bool>,
    page: Cell<Page>,
    progress_percent: Cell<u32>,
    canvas_brush: Cell<isize>,
    icon: Cell<isize>,
}

pub struct Win32Wizard {
    hwnd: HWND,
    title: HWND,
    body: HWND,
    progress: HWND,
    progress_text: HWND,
    details: HWND,
    finish_glyph: HWND,
    space_hint: HWND,
    directory: HWND,
    browse: HWND,
    location_label: HWND,
    components_label: HWND,
    separator: HWND,
    header_rule: HWND,
    license_text: HWND,
    license_accept: HWND,
    sidebar_logo: HWND,
    sidebar_title: HWND,
    sidebar_subtitle: HWND,
    back: HWND,
    next: HWND,
    cancel: HWND,
    checkboxes: Vec<(i32, HWND)>,
    detail_lines: Vec<String>,
    shared: Box<Shared>,
    page: Page,
    license_required: bool,
    license_accepted: bool,
    title_font: isize,
    body_font: isize,
    label_font: isize,
    brand_font: isize,
    small_font: isize,
    glyph_font: isize,
    scale: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Welcome,
    Checklist,
    Directory,
    License,
    Summary,
    Progress,
    Finish,
}

fn rgb(color: (u8, u8, u8)) -> COLORREF {
    COLORREF(u32::from(color.0) | (u32::from(color.1) << 8) | (u32::from(color.2) << 16))
}

impl Win32Wizard {
    pub fn create(title: &str, subtitle: &str) -> Result<Box<Win32Wizard>, rsis_ir::RsisError> {
        unsafe {
            static DPI: Once = Once::new();
            DPI.call_once(|| {
                let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            });
            let dpi = GetDpiForSystem().max(96);
            let scale = dpi as f32 / 96.0;
            let s = |value: i32| (value as f32 * scale).round() as i32;

            let instance = GetModuleHandleW(None).map_err(win_err)?;
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_PROGRESS_CLASS,
            })
            .ok()
            .map_err(win_err)?;

            let class_name = to_wide("RsisWizardWindow");
            let icon_ordinal = std::ptr::without_provenance::<u16>(1);
            let rail_ordinal = std::ptr::without_provenance::<u16>(2);
            let rail_by_name = LoadImageW(
                Some(HINSTANCE(instance.0)),
                PCWSTR(RAIL_ICON_NAME.as_ptr()),
                IMAGE_ICON,
                s(64),
                s(64),
                LR_DEFAULTCOLOR,
            )
            .unwrap_or_default();
            let icon = LoadIconW(Some(HINSTANCE(instance.0)), PCWSTR(icon_ordinal))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default();
            let large_icon = LoadImageW(
                Some(HINSTANCE(instance.0)),
                PCWSTR(icon_ordinal),
                IMAGE_ICON,
                s(64),
                s(64),
                LR_DEFAULTCOLOR,
            )
            .unwrap_or_default();
            let rail_icon = if !rail_by_name.0.is_null() {
                rail_by_name
            } else {
                LoadImageW(
                    Some(HINSTANCE(instance.0)),
                    PCWSTR(rail_ordinal),
                    IMAGE_ICON,
                    s(64),
                    s(64),
                    LR_DEFAULTCOLOR,
                )
                .unwrap_or_default()
            };
            let window_class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: HINSTANCE(instance.0),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: icon,
                hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&window_class);
            let caption = format!("{title} Setup");
            let title_wide = to_wide(&caption);
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let mut window_rect = RECT {
                left: 0,
                top: 0,
                right: s(CLIENT_WIDTH),
                bottom: s(CLIENT_HEIGHT),
            };
            let _ =
                AdjustWindowRectExForDpi(&mut window_rect, style, false, WINDOW_EX_STYLE(0), dpi);
            let width = window_rect.right - window_rect.left;
            let height = window_rect.bottom - window_rect.top;
            let (x, y) = centered_position(width, height);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                style,
                x,
                y,
                width,
                height,
                None,
                None,
                Some(HINSTANCE(instance.0)),
                None,
            )
            .map_err(win_err)?;

            let title_font = make_font("Segoe UI", s(24), FW_SEMIBOLD.0 as i32);
            let body_font = make_font("Segoe UI", s(14), FW_NORMAL.0 as i32);
            let label_font = make_font("Segoe UI", s(14), FW_SEMIBOLD.0 as i32);
            let brand_font = make_font("Segoe UI", s(21), FW_BOLD.0 as i32);
            let small_font = make_font("Segoe UI", s(12), FW_NORMAL.0 as i32);
            let glyph_font = make_font("Segoe UI", s(44), FW_SEMIBOLD.0 as i32);
            let canvas_brush = CreateSolidBrush(rgb(COLOR_CANVAS));

            let mut wizard = Win32Wizard {
                hwnd,
                title: HWND::default(),
                body: HWND::default(),
                progress: HWND::default(),
                progress_text: HWND::default(),
                details: HWND::default(),
                finish_glyph: HWND::default(),
                space_hint: HWND::default(),
                directory: HWND::default(),
                browse: HWND::default(),
                location_label: HWND::default(),
                components_label: HWND::default(),
                separator: HWND::default(),
                header_rule: HWND::default(),
                license_text: HWND::default(),
                license_accept: HWND::default(),
                sidebar_logo: HWND::default(),
                sidebar_title: HWND::default(),
                sidebar_subtitle: HWND::default(),
                back: HWND::default(),
                next: HWND::default(),
                cancel: HWND::default(),
                checkboxes: Vec::new(),
                detail_lines: Vec::new(),
                shared: Box::new(Shared {
                    events: RefCell::new(VecDeque::new()),
                    checkbox_ids: RefCell::new(Vec::new()),
                    directory_pending: RefCell::new(false),
                    license_required: Cell::new(false),
                    next_button: Cell::new(0),
                    progress_active: Cell::new(false),
                    finish_success: Cell::new(true),
                    page: Cell::new(Page::Welcome),
                    progress_percent: Cell::new(0),
                    canvas_brush: Cell::new(0),
                    icon: Cell::new(0),
                }),
                page: Page::Welcome,
                license_required: false,
                license_accepted: false,
                title_font: title_font.0 as isize,
                body_font: body_font.0 as isize,
                label_font: label_font.0 as isize,
                brand_font: brand_font.0 as isize,
                small_font: small_font.0 as isize,
                glyph_font: glyph_font.0 as isize,
                scale,
            };

            wizard.title = wizard.create_static(ID_TITLE, CONTENT_LEFT, 24, CONTENT_WIDTH, 58);
            wizard.body = wizard.create_static(ID_BODY, CONTENT_LEFT, 94, CONTENT_WIDTH, 92);
            wizard.sidebar_logo = wizard.create_control(
                &to_wide("STATIC"),
                ID_SIDEBAR_LOGO,
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | 0x0001 | 0x00000200),
                20,
                32,
                56,
                56,
            );
            wizard.sidebar_title =
                wizard.create_static(ID_SIDEBAR_TITLE, 20, 100, SIDEBAR_WIDTH - 40, 64);
            wizard.sidebar_subtitle = wizard.create_static(
                ID_SIDEBAR_SUBTITLE,
                20,
                CLIENT_HEIGHT - 44,
                SIDEBAR_WIDTH - 40,
                24,
            );
            wizard.components_label =
                wizard.create_static(ID_COMPONENTS_LABEL, CONTENT_LEFT, 154, CONTENT_WIDTH, 18);
            wizard.location_label =
                wizard.create_static(ID_LOCATION_LABEL, CONTENT_LEFT, 176, CONTENT_WIDTH, 18);
            wizard.directory = wizard.create_control(
                &to_wide("EDIT"),
                ID_DIRECTORY,
                WINDOW_STYLE(
                    (WS_CHILD.0 | WS_TABSTOP.0 | WS_BORDER.0)
                        | (ES_LEFT as u32)
                        | (ES_AUTOHSCROLL as u32)
                        | 0x0004,
                ),
                CONTENT_LEFT,
                194,
                CONTENT_WIDTH - 104,
                26,
            );
            wizard.browse =
                wizard.create_button("Browse...", ID_BROWSE, CONTENT_RIGHT - 96, 192, 96, 30);
            wizard.license_text = wizard.create_control(
                &to_wide("EDIT"),
                ID_LICENSE_TEXT,
                WINDOW_STYLE(
                    (WS_CHILD.0 | WS_TABSTOP.0 | WS_BORDER.0 | 0x0020_0000)
                        | 0x0004
                        | 0x0800
                        | 0x0040,
                ),
                CONTENT_LEFT,
                132,
                CONTENT_WIDTH,
                158,
            );
            wizard.license_accept = wizard.create_control(
                &to_wide("BUTTON"),
                ID_LICENSE_ACCEPT,
                WINDOW_STYLE((WS_CHILD.0 | WS_TABSTOP.0) | (BS_AUTOCHECKBOX as u32)),
                CONTENT_LEFT,
                294,
                CONTENT_WIDTH,
                22,
            );
            set_text(
                wizard.license_accept,
                "I accept the terms of the license agreement",
            );
            wizard.progress = wizard.create_control(
                PROGRESS_CLASSW.as_wide(),
                ID_PROGRESS,
                WINDOW_STYLE(WS_CHILD.0),
                CONTENT_LEFT,
                148,
                CONTENT_WIDTH,
                14,
            );
            wizard.progress_text =
                wizard.create_static(ID_PROGRESS_TEXT, CONTENT_LEFT, 170, CONTENT_WIDTH, 20);
            wizard.details = wizard.create_control(
                &to_wide("EDIT"),
                ID_PROGRESS_DETAILS,
                WINDOW_STYLE((WS_CHILD.0 | WS_BORDER.0 | 0x0020_0000) | 0x0004 | 0x0800 | 0x0040),
                CONTENT_LEFT,
                194,
                CONTENT_WIDTH,
                118,
            );
            wizard.finish_glyph = wizard.create_static(ID_FINISH_GLYPH, CONTENT_LEFT, 116, 48, 52);
            wizard.space_hint =
                wizard.create_static(ID_SPACE_HINT, CONTENT_LEFT, 232, CONTENT_WIDTH, 20);
            wizard.separator = wizard.create_control(
                &to_wide("STATIC"),
                ID_SEPARATOR,
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | 0x10),
                CONTENT_LEFT,
                SEPARATOR_Y,
                CONTENT_WIDTH,
                2,
            );
            wizard.header_rule = wizard.create_control(
                &to_wide("STATIC"),
                ID_HEADER_RULE,
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | 0x10),
                CONTENT_LEFT,
                84,
                CONTENT_WIDTH,
                2,
            );
            wizard.back =
                wizard.create_button("Back", ID_BACK, 348, BUTTON_Y, BUTTON_WIDTH, BUTTON_HEIGHT);
            wizard.next =
                wizard.create_button("Next", ID_NEXT, 440, BUTTON_Y, BUTTON_WIDTH, BUTTON_HEIGHT);
            wizard.cancel = wizard.create_button(
                "Cancel",
                ID_CANCEL,
                532,
                BUTTON_Y,
                BUTTON_WIDTH,
                BUTTON_HEIGHT,
            );

            wizard.apply_fonts();
            let margins = 4isize | (4isize << 16);
            SendMessageW(
                wizard.directory,
                0x00D3,
                Some(WPARAM(0x0001 | 0x0002)),
                Some(LPARAM(margins)),
            );
            let text_rect = RECT {
                left: s(6),
                top: s(4),
                right: s(CONTENT_WIDTH - 104) - s(4),
                bottom: s(26) - s(4),
            };
            SendMessageW(
                wizard.directory,
                0x00B3,
                Some(WPARAM(0)),
                Some(LPARAM(&text_rect as *const RECT as isize)),
            );
            set_text(wizard.sidebar_title, title);
            set_text(wizard.sidebar_subtitle, subtitle);
            set_text(wizard.sidebar_logo, "");
            set_text(wizard.components_label, "Components and tasks:");
            set_text(wizard.location_label, "Install location:");

            wizard.shared.canvas_brush.set(canvas_brush.0 as isize);
            wizard.shared.icon.set(if !rail_icon.0.is_null() {
                rail_icon.0 as isize
            } else if !large_icon.0.is_null() {
                large_icon.0 as isize
            } else {
                icon.0 as isize
            });
            let boxed = Box::new(wizard);
            let shared = &*boxed.shared as *const Shared as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared);
            let _ = ShowWindow(hwnd, SW_SHOW);
            Ok(boxed)
        }
    }

    fn apply_fonts(&self) {
        let controls: [(HWND, isize); 18] = [
            (self.title, self.title_font),
            (self.body, self.body_font),
            (self.progress_text, self.label_font),
            (self.details, self.small_font),
            (self.space_hint, self.small_font),
            (self.finish_glyph, self.glyph_font),
            (self.directory, self.body_font),
            (self.browse, self.body_font),
            (self.license_text, self.body_font),
            (self.license_accept, self.body_font),
            (self.sidebar_logo, self.brand_font),
            (self.sidebar_title, self.brand_font),
            (self.sidebar_subtitle, self.small_font),
            (self.location_label, self.label_font),
            (self.components_label, self.label_font),
            (self.back, self.body_font),
            (self.next, self.body_font),
            (self.cancel, self.body_font),
        ];
        for (control, font) in controls {
            unsafe {
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(font as usize)),
                    Some(LPARAM(1)),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create_control(
        &self,
        class: &[u16],
        id: i32,
        style: WINDOW_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> HWND {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let scale = self.scale;
            let s = move |value: i32| (value as f32 * scale).round() as i32;
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class.as_ptr()),
                PCWSTR(class.as_ptr()),
                style,
                s(x),
                s(y),
                s(w),
                s(h),
                Some(self.hwnd),
                Some(HMENU(id as isize as *mut core::ffi::c_void)),
                Some(HINSTANCE(instance.0)),
                None,
            )
            .unwrap_or_default()
        }
    }

    fn create_static(&self, id: i32, x: i32, y: i32, w: i32, h: i32) -> HWND {
        self.create_control(
            &to_wide("STATIC"),
            id,
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
            x,
            y,
            w,
            h,
        )
    }

    fn create_button(&self, text: &str, id: i32, x: i32, y: i32, w: i32, h: i32) -> HWND {
        let style = if id == ID_NEXT {
            BS_DEFPUSHBUTTON as u32
        } else {
            BS_PUSHBUTTON as u32
        };
        let handle = self.create_control(
            &to_wide("BUTTON"),
            id,
            WINDOW_STYLE((WS_CHILD.0 | WS_TABSTOP.0) | style),
            x,
            y,
            w,
            h,
        );
        set_text(handle, text);
        handle
    }

    fn clear_checkboxes(&mut self) {
        unsafe {
            for (_, handle) in self.checkboxes.drain(..) {
                let _ = DestroyWindow(handle);
            }
        }
        self.shared.checkbox_ids.borrow_mut().clear();
    }

    fn render_checklist(&mut self, items: &[CheckItem]) {
        self.clear_checkboxes();
        for (index, item) in items.iter().take(MAX_VISIBLE_ITEMS).enumerate() {
            let id = CHECKBOX_BASE + index as i32;
            let handle = self.create_control(
                &to_wide("BUTTON"),
                id,
                WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0) | (BS_AUTOCHECKBOX as u32)),
                CONTENT_LEFT + 16,
                CHECK_START + index as i32 * CHECK_SPACING,
                CONTENT_WIDTH - 16,
                22,
            );
            unsafe {
                SendMessageW(
                    handle,
                    WM_SETFONT,
                    Some(WPARAM(self.body_font as usize)),
                    Some(LPARAM(1)),
                );
            }
            set_text(handle, &item.label);
            unsafe {
                let check = if item.checked { 1 } else { 0 };
                SendMessageW(
                    handle,
                    BM_SETCHECK,
                    Some(WPARAM(check as usize)),
                    Some(LPARAM(0)),
                );
            }
            self.checkboxes.push((id, handle));
            self.shared.checkbox_ids.borrow_mut().push(item.id.clone());
        }
    }

    fn directory_text(&self) -> String {
        let mut buffer = vec![0u16; 4096];
        let length = unsafe { GetWindowTextW(self.directory, &mut buffer) };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
            .replace(['\r', '\n'], "")
            .trim()
            .to_string()
    }

    fn hide_controls(&self) {
        unsafe {
            for (_, handle) in &self.checkboxes {
                let _ = ShowWindow(*handle, SW_HIDE);
            }
            for control in [
                self.components_label,
                self.location_label,
                self.directory,
                self.browse,
                self.license_text,
                self.license_accept,
                self.progress,
                self.progress_text,
                self.details,
                self.space_hint,
                self.finish_glyph,
            ] {
                let _ = ShowWindow(control, SW_HIDE);
            }
        }
    }

    fn show_navigation(&self, next: bool, cancel: bool) {
        unsafe {
            let _ = ShowWindow(self.next, if next { SW_SHOW } else { SW_HIDE });
            let _ = ShowWindow(self.cancel, if cancel { SW_SHOW } else { SW_HIDE });
        }
    }

    fn show_directory(&self, directory: &str, allow_browse: bool) {
        set_text(self.directory, directory);
        unsafe {
            let _ = ShowWindow(self.location_label, SW_SHOW);
            let _ = ShowWindow(self.directory, SW_SHOW);
            let _ = EnableWindow(self.directory, allow_browse);
            let _ = ShowWindow(self.browse, if allow_browse { SW_SHOW } else { SW_HIDE });
        }
    }

    fn show_license(&mut self, text: &str, accepted: bool, required: bool) {
        self.license_required = required;
        self.license_accepted = accepted;
        self.shared.license_required.set(required);
        self.shared.next_button.set(self.next.0 as isize);
        let normalized = text.replace("\r\n", "\n").replace('\n', "\r\n");
        set_text(self.license_text, &normalized);
        unsafe {
            let check = if accepted { 1 } else { 0 };
            SendMessageW(
                self.license_accept,
                BM_SETCHECK,
                Some(WPARAM(check as usize)),
                Some(LPARAM(0)),
            );
            let _ = ShowWindow(self.license_text, SW_SHOW);
            let _ = ShowWindow(self.license_accept, SW_SHOW);
            let _ = EnableWindow(self.next, !required || accepted);
        }
    }

    fn place(&self, control: HWND, x: i32, y: i32, w: i32, h: i32) {
        let scale = self.scale;
        let s = move |value: i32| (value as f32 * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(
                control,
                None,
                s(x),
                s(y),
                s(w),
                s(h),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn push_detail(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if self.detail_lines.last().is_some_and(|last| last == line) {
            return;
        }
        self.detail_lines.push(line.to_string());
        if self.detail_lines.len() > 200 {
            self.detail_lines.remove(0);
        }
        let text = self.detail_lines.join("\r\n");
        set_text(self.details, &text);
        unsafe {
            SendMessageW(self.details, 0x0115, Some(WPARAM(7)), Some(LPARAM(0)));
        }
    }
}
impl Drop for Win32Wizard {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
            for font in [
                self.title_font,
                self.body_font,
                self.brand_font,
                self.small_font,
                self.glyph_font,
            ] {
                if font != 0 {
                    let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(
                        font as *mut core::ffi::c_void,
                    ));
                }
            }
            let canvas_brush = self.shared.canvas_brush.get();
            if canvas_brush != 0 {
                let _ = DeleteObject(HGDIOBJ(canvas_brush as *mut core::ffi::c_void));
            }
        }
    }
}

impl WizardSurface for Win32Wizard {
    fn show_page(&mut self, page: WizardPage) {
        self.hide_controls();
        self.place(self.title, CONTENT_LEFT, 24, CONTENT_WIDTH, 58);
        self.place(self.body, CONTENT_LEFT, 94, CONTENT_WIDTH, 92);
        match page {
            WizardPage::Welcome { title, body } => {
                self.page = Page::Welcome;
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.place(self.body, CONTENT_LEFT, 108, CONTENT_WIDTH, 200);
                self.show_navigation(true, true);
            }
            WizardPage::Checklist { title, body, items } => {
                self.page = Page::Checklist;
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.render_checklist(&items);
                self.show_navigation(true, true);
            }
            WizardPage::Directory {
                title,
                body,
                directory,
                allow_browse,
                required_bytes,
            } => {
                self.page = Page::Directory;
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.show_directory(&directory, allow_browse);
                if required_bytes > 0 {
                    set_text(
                        self.space_hint,
                        &format!("Space required: {}", format_size(required_bytes)),
                    );
                    unsafe {
                        let _ = ShowWindow(self.space_hint, SW_SHOW);
                    }
                }
                self.show_navigation(true, true);
            }
            WizardPage::License {
                title,
                body,
                text,
                required_acceptance,
                accepted,
            } => {
                self.page = Page::License;
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.show_license(&text, accepted, required_acceptance);
                self.show_navigation(true, true);
            }
            WizardPage::Summary { title, body } => {
                self.page = Page::Summary;
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.place(self.body, CONTENT_LEFT, 104, CONTENT_WIDTH, 214);
                self.show_navigation(true, true);
            }
            WizardPage::Progress { title, body } => {
                self.page = Page::Progress;
                self.detail_lines.clear();
                set_text(self.title, &title);
                set_text(self.body, &body);
                self.place(self.body, CONTENT_LEFT, 94, CONTENT_WIDTH, 40);
                self.shared.progress_percent.set(0);
                set_text(self.progress_text, "0%");
                set_text(self.details, "");
                unsafe {
                    let _ = ShowWindow(self.progress_text, SW_SHOW);
                    let _ = ShowWindow(self.details, SW_SHOW);
                }
                self.show_navigation(false, true);
                set_text(self.cancel, "Cancel");
                unsafe {
                    let _ = EnableWindow(self.cancel, true);
                }
            }
            WizardPage::Finish {
                title,
                body,
                success,
            } => {
                self.page = Page::Finish;
                self.shared.finish_success.set(success);
                set_text(self.title, &title);
                set_text(self.body, &body);
                set_text(
                    self.finish_glyph,
                    if success { "\u{2713}" } else { "\u{2715}" },
                );
                self.place(self.body, CONTENT_LEFT + 56, 118, CONTENT_WIDTH - 56, 150);
                unsafe {
                    let _ = ShowWindow(self.finish_glyph, SW_SHOW);
                }
                self.show_navigation(false, true);
                set_text(self.cancel, "Close");
            }
        }
        self.shared.page.set(self.page);
        self.shared.progress_active.set(self.page == Page::Progress);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn set_progress(&mut self, done: usize, total: usize, status: &str) {
        let percent = match done.saturating_mul(100).checked_div(total) {
            Some(value) => value.min(100),
            None => 0,
        };
        self.shared.progress_percent.set(percent as u32);
        set_text(
            self.progress_text,
            &format!("{percent}%  -  {done} / {total} steps"),
        );
        if !status.is_empty() {
            self.push_detail(status);
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn set_status(&mut self, status: &str) {
        if self.page == Page::Progress {
            self.push_detail(status);
        } else {
            set_text(self.body, status);
        }
    }

    fn browse_directory(&mut self, current: &str) -> Option<String> {
        let path = pick_directory(current)?;
        set_text(self.directory, &path);
        self.shared
            .events
            .borrow_mut()
            .push_back(WizardEvent::Directory(path.clone()));
        Some(path)
    }

    fn poll(&mut self) -> Option<WizardEvent> {
        pump_messages(self.hwnd);
        if self.page == Page::Directory {
            let pending = *self.shared.directory_pending.borrow();
            let front_is_next = matches!(
                self.shared.events.borrow().front(),
                Some(WizardEvent::Command(WizardCommand::Next))
            );
            if front_is_next && !pending {
                self.shared.events.borrow_mut().pop_front();
                self.shared
                    .events
                    .borrow_mut()
                    .push_front(WizardEvent::Command(WizardCommand::Next));
                *self.shared.directory_pending.borrow_mut() = true;
                let directory = self.directory_text();
                if !directory.is_empty() {
                    return Some(WizardEvent::Directory(directory));
                }
            }
        }
        let event = self.shared.events.borrow_mut().pop_front();
        if matches!(event, Some(WizardEvent::Command(WizardCommand::Next))) {
            *self.shared.directory_pending.borrow_mut() = false;
        }
        event
    }

    fn close(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    fn set_back_enabled(&mut self, enabled: bool) {
        unsafe {
            let _ = ShowWindow(self.back, if enabled { SW_SHOW } else { SW_HIDE });
        }
    }

    fn set_next_label(&mut self, label: &str) {
        if !label.is_empty() {
            set_text(self.next, label);
        }
    }
}
fn set_text(handle: HWND, text: &str) {
    unsafe {
        let wide = to_wide(text);
        let _ = SetWindowTextW(handle, PCWSTR(wide.as_ptr()));
    }
}

fn pump_messages(hwnd: HWND) {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let shared_pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            return LRESULT(0);
        }
        WM_CTLCOLORSTATIC => {
            let control = HWND(lparam.0 as *mut core::ffi::c_void);
            let id = GetDlgCtrlID(control);
            let dc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut core::ffi::c_void);
            let page = if shared_pointer.is_null() {
                Page::Welcome
            } else {
                (*shared_pointer).page.get()
            };
            unsafe {
                match id {
                    ID_SIDEBAR_TITLE | ID_SIDEBAR_SUBTITLE => {
                        let _ = SetBkMode(dc, TRANSPARENT);
                        let _ = SetTextColor(dc, COLORREF(0x00FF_FFFF));
                        return LRESULT(
                            GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH).0 as isize,
                        );
                    }
                    ID_SIDEBAR_LOGO => {
                        let _ = SetBkMode(dc, TRANSPARENT);
                        let _ = SetTextColor(dc, rgb(COLOR_ACCENT));
                        return LRESULT(
                            GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH).0 as isize,
                        );
                    }
                    ID_TITLE => {
                        let _ = SetTextColor(dc, rgb(COLOR_TITLE));
                    }
                    ID_FINISH_GLYPH => {
                        let success = if shared_pointer.is_null() {
                            true
                        } else {
                            (*shared_pointer).finish_success.get()
                        };
                        let _ = SetTextColor(
                            dc,
                            rgb(if success { COLOR_SUCCESS } else { COLOR_ERROR }),
                        );
                    }
                    _ => {
                        let _ = SetTextColor(dc, rgb(COLOR_TEXT));
                    }
                }
            }
            let on_card = (id == ID_BODY
                && matches!(page, Page::Welcome | Page::Summary | Page::Finish))
                || id == ID_FINISH_GLYPH
                || (id == ID_SPACE_HINT && page == Page::Directory)
                || (id == ID_LOCATION_LABEL && page == Page::Directory);
            if on_card {
                return LRESULT(GetStockObject(WHITE_BRUSH).0 as isize);
            }
            let canvas = if shared_pointer.is_null() {
                0
            } else {
                (*shared_pointer).canvas_brush.get()
            };
            if canvas != 0 {
                return LRESULT(canvas);
            }
            return LRESULT(GetStockObject(WHITE_BRUSH).0 as isize);
        }
        _ => {}
    }
    if !shared_pointer.is_null() {
        let shared = &*shared_pointer;
        match msg {
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as i32;
                match id {
                    ID_NEXT => push_shared(shared, WizardEvent::Command(WizardCommand::Next)),
                    ID_BACK => push_shared(shared, WizardEvent::Command(WizardCommand::Back)),
                    ID_CANCEL => push_shared(shared, WizardEvent::Command(WizardCommand::Cancel)),
                    ID_LICENSE_ACCEPT => {
                        let handle = child_handle(hwnd, ID_LICENSE_ACCEPT);
                        let state =
                            SendMessageW(handle, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0)));
                        let accepted = state.0 != 0;
                        push_shared(shared, WizardEvent::Accepted(accepted));
                        let required = shared.license_required.get();
                        let next = HWND(shared.next_button.get() as *mut core::ffi::c_void);
                        let _ = EnableWindow(next, !required || accepted);
                    }
                    ID_BROWSE => {
                        let current = child_text(hwnd, ID_DIRECTORY);
                        if let Some(path) = pick_directory(&current) {
                            let child = child_handle(hwnd, ID_DIRECTORY);
                            set_text(child, &path);
                            push_shared(shared, WizardEvent::Directory(path));
                        }
                    }
                    _ if id >= CHECKBOX_BASE => {
                        let index = (id - CHECKBOX_BASE) as usize;
                        let item = shared.checkbox_ids.borrow().get(index).cloned();
                        if let Some(item) = item {
                            let handle = child_handle(hwnd, id);
                            let state =
                                SendMessageW(handle, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0)));
                            push_shared(
                                shared,
                                WizardEvent::Toggle {
                                    id: item,
                                    checked: state.0 != 0,
                                },
                            );
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                if shared.progress_active.get() {
                    return LRESULT(0);
                }
                push_shared(shared, WizardEvent::Command(WizardCommand::Close));
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
    } else if msg == WM_COMMAND {
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut paint_struct = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint_struct);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let canvas = CreateSolidBrush(rgb(COLOR_CANVAS));
        FillRect(dc, &client, canvas);
        let _ = DeleteObject(HGDIOBJ(canvas.0));

        let scale_all = client.right as f32 / CLIENT_WIDTH as f32;
        let s = |value: i32| (value as f32 * scale_all).round() as i32;
        let footer_top = (SEPARATOR_Y as f32 * scale_all).round() as i32;
        let footer = RECT {
            left: 0,
            top: footer_top,
            right: client.right,
            bottom: client.bottom,
        };
        let footer_brush = CreateSolidBrush(rgb(COLOR_FOOTER));
        FillRect(dc, &footer, footer_brush);
        let _ = DeleteObject(HGDIOBJ(footer_brush.0));
        let hairline = RECT {
            left: 0,
            top: footer_top,
            right: client.right,
            bottom: footer_top + 1,
        };
        let border_brush = CreateSolidBrush(rgb(COLOR_BORDER));
        FillRect(dc, &hairline, border_brush);
        let _ = DeleteObject(HGDIOBJ(border_brush.0));

        let sidebar_width =
            (SIDEBAR_WIDTH as f32 * (client.right as f32 / CLIENT_WIDTH as f32)).round() as i32;
        let steps = 64;
        for step in 0..steps {
            let ratio = step as f32 / steps as f32;
            let color = (
                lerp(COLOR_SIDEBAR_TOP.0, COLOR_SIDEBAR_BOTTOM.0, ratio),
                lerp(COLOR_SIDEBAR_TOP.1, COLOR_SIDEBAR_BOTTOM.1, ratio),
                lerp(COLOR_SIDEBAR_TOP.2, COLOR_SIDEBAR_BOTTOM.2, ratio),
            );
            let top = client.top + (client.bottom - client.top) * step / steps;
            let bottom = client.top + (client.bottom - client.top) * (step + 1) / steps;
            let band = RECT {
                left: 0,
                top,
                right: sidebar_width,
                bottom: bottom + 1,
            };
            let brush = CreateSolidBrush(rgb(color));
            FillRect(dc, &band, brush);
            let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(brush.0));
        }

        let accent = RECT {
            left: sidebar_width,
            top: 0,
            right: sidebar_width + 3,
            bottom: client.bottom,
        };
        let brush = CreateSolidBrush(rgb(COLOR_ACCENT));
        FillRect(dc, &accent, brush);
        let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(brush.0));

        let icon = shared_icon(hwnd);
        if icon != 0 {
            let icon_size = (56.0 * scale_all).round() as i32;
            let icon_x = (20.0 * scale_all).round() as i32;
            let icon_y = (32.0 * scale_all).round() as i32;
            let _ = DrawIconEx(
                dc,
                icon_x,
                icon_y,
                windows::Win32::UI::WindowsAndMessaging::HICON(icon as *mut core::ffi::c_void),
                icon_size,
                icon_size,
                0,
                None,
                DI_NORMAL,
            );
        }

        let shared_pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
        if !shared_pointer.is_null() {
            let shared = &*shared_pointer;
            let page = shared.page.get();
            let card = match page {
                Page::Welcome => Some((CONTENT_LEFT - 14, 96, CONTENT_RIGHT + 14, 312)),
                Page::Summary => Some((CONTENT_LEFT - 14, 96, CONTENT_RIGHT + 14, 320)),
                Page::Finish => Some((CONTENT_LEFT - 14, 104, CONTENT_RIGHT + 14, 284)),
                Page::Directory => Some((CONTENT_LEFT - 14, 164, CONTENT_RIGHT + 14, 272)),
                _ => None,
            };
            if let Some((left, top, right, bottom)) = card {
                let rect = RECT {
                    left: s(left),
                    top: s(top),
                    right: s(right),
                    bottom: s(bottom),
                };
                draw_card(dc, rect, s(10));
            }
            if page == Page::Progress {
                let track = RECT {
                    left: s(CONTENT_LEFT),
                    top: s(148),
                    right: s(CONTENT_RIGHT),
                    bottom: s(156),
                };
                fill_round(dc, track, s(4), COLOR_TRACK);
                let percent = shared.progress_percent.get().min(100);
                if percent > 0 {
                    let mut fill = track;
                    fill.right = track.left + (track.right - track.left) * percent as i32 / 100;
                    fill_round(dc, fill, s(4), COLOR_ACCENT);
                }
            }
            let accent = RECT {
                left: s(CONTENT_LEFT),
                top: s(83),
                right: s(CONTENT_LEFT + 36),
                bottom: s(85),
            };
            let accent_brush = CreateSolidBrush(rgb(COLOR_ACCENT));
            FillRect(dc, &accent, accent_brush);
            let _ = DeleteObject(HGDIOBJ(accent_brush.0));
        }
        let _ = EndPaint(hwnd, &paint_struct);
        let _ = dc;
    }
}

fn fill_round(
    dc: windows::Win32::Graphics::Gdi::HDC,
    rect: RECT,
    radius: i32,
    color: (u8, u8, u8),
) {
    unsafe {
        let brush = CreateSolidBrush(rgb(color));
        let old_brush = SelectObject(dc, HGDIOBJ(brush.0));
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let _ = RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        let _ = SelectObject(dc, old_pen);
        let _ = SelectObject(dc, old_brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn draw_card(dc: windows::Win32::Graphics::Gdi::HDC, rect: RECT, radius: i32) {
    fill_round(dc, rect, radius, (255, 255, 255));
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, rgb(COLOR_BORDER));
        let old_pen = SelectObject(dc, HGDIOBJ(pen.0));
        let old_brush = SelectObject(
            dc,
            GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH),
        );
        let _ = RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        let _ = SelectObject(dc, old_brush);
        let _ = SelectObject(dc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}
fn shared_icon(hwnd: HWND) -> isize {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared };
    if pointer.is_null() {
        0
    } else {
        unsafe { (*pointer).icon.get() }
    }
}
fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let value = bytes as f64;
    if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn lerp(from: u8, to: u8, ratio: f32) -> u8 {
    (f32::from(from) + (f32::from(to) - f32::from(from)) * ratio)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn push_shared(shared: &Shared, event: WizardEvent) {
    shared.events.borrow_mut().push_back(event);
}

fn child_text(parent: HWND, id: i32) -> String {
    let child = child_handle(parent, id);
    let mut buffer = vec![0u16; 1024];
    let length = unsafe { GetWindowTextW(child, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn child_handle(parent: HWND, id: i32) -> HWND {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(parent), id).unwrap_or_default()
    }
}

fn make_font(face: &str, height: i32, weight: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    let face_wide = to_wide(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
            PCWSTR(face_wide.as_ptr()),
        )
    }
}

fn centered_position(width: i32, height: i32) -> (i32, i32) {
    unsafe {
        let screen_width = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
        );
        let screen_height = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
        );
        (
            (screen_width - width).max(0) / 2,
            (screen_height - height).max(0) / 2,
        )
    }
}

fn pick_directory(current: &str) -> Option<String> {
    let _ = current;
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_err() {
            return None;
        }
        let result = (|| -> Option<String> {
            let dialog: IFileDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
            dialog.Show(None).ok()?;
            let item: IShellItem = dialog.GetResult().ok()?;
            let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let text = super::wide::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0 as *const core::ffi::c_void));
            Some(text)
        })();
        CoUninitialize();
        result
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win_err(error: windows::core::Error) -> rsis_ir::RsisError {
    rsis_ir::RsisError::Platform(format!("win32 ui: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    #[test]
    fn creates_posts_and_closes_wizard_window() {
        let mut wizard = Win32Wizard::create("RSIS Wizard Test", "Version 1.0.0").unwrap();
        wizard.show_page(WizardPage::Welcome {
            title: "Welcome".to_string(),
            body: "test".to_string(),
        });
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(wizard.hwnd),
                WM_COMMAND,
                WPARAM(ID_NEXT as usize),
                LPARAM(0),
            );
        }
        let event = wizard.poll();
        assert_eq!(event, Some(WizardEvent::Command(WizardCommand::Next)));
        wizard.close();
    }

    #[test]
    fn directory_page_shows_space_required() {
        let mut wizard = Win32Wizard::create("RSIS Directory Test", "Version 1.0.0").unwrap();
        wizard.show_page(WizardPage::Directory {
            title: "Choose Install Location".to_string(),
            body: "body".to_string(),
            directory: "C:\\Apps".to_string(),
            allow_browse: true,
            required_bytes: 5 * 1024 * 1024,
        });
        assert!(unsafe { IsWindowVisible(wizard.space_hint).as_bool() });
        let text = control_text(wizard.space_hint);
        assert!(text.contains("5.0 MB"), "{text}");
        wizard.show_page(WizardPage::Welcome {
            title: "Welcome".to_string(),
            body: "body".to_string(),
        });
        assert!(!unsafe { IsWindowVisible(wizard.space_hint).as_bool() });
        wizard.close();
    }
    #[test]
    fn progress_page_shows_percent_and_details() {
        let mut wizard = Win32Wizard::create("RSIS Progress Test", "Version 1.0.0").unwrap();
        wizard.show_page(WizardPage::Progress {
            title: "Installing".to_string(),
            body: "Please wait".to_string(),
        });
        assert!(unsafe { IsWindowVisible(wizard.cancel).as_bool() });
        wizard.set_status("copying payload.bin");
        wizard.set_progress(1, 4, "");
        let percent = control_text(wizard.progress_text);
        assert!(percent.contains("25%"), "{percent}");
        assert!(percent.contains("1 / 4"), "{percent}");
        let details = control_text(wizard.details);
        assert!(details.contains("copying payload.bin"), "{details}");
        wizard.set_progress(2, 4, "writing registry");
        assert!(control_text(wizard.details).contains("writing registry"));
        wizard.close();
    }

    fn control_text(handle: HWND) -> String {
        let mut buffer = vec![0u16; 4096];
        let length = unsafe { GetWindowTextW(handle, &mut buffer) };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
    }
}
