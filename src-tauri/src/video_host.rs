#![cfg(windows)]
/**
 * Native child HWND that hosts mpv's video output.
 * Sized over the React video-region div via set_geometry(); its HWND is
 * the one we pass to mpv via the `wid` property.
 *
 * The wndproc handles wheel/middle-drag/double-click and forwards them
 * to the Player as zoom/pan/reset commands. An Arc<Player> is stashed in
 * GWLP_USERDATA so the wndproc can reach the player without globals.
 */
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use tauri::Emitter;

use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    OleInitialize, RegisterDragDrop, CF_HDROP, IDropTarget, IDropTarget_Impl, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowLongPtrW, MoveWindow, RegisterClassExW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HCURSOR,
    HICON, HMENU, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WHEEL_DELTA,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOPARENTNOTIFY,
    WS_VISIBLE,
};

use crate::player::Player;

/// Shared slot for the player reference, set after VideoHost is created (the
/// player needs the HWND from VideoHost, so we wire the link up after the fact).
/// Both the wndproc (HostData) and the IDropTarget hold a clone of this Arc.
type PlayerSlot = Arc<parking_lot::RwLock<Option<Arc<Player>>>>;

const CLASS_NAME: &str = "PlayerSageVideoHost";

static CLASS_REGISTERED: OnceLock<()> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Per-window state attached via GWLP_USERDATA. Boxed so we have a stable
/// address; dropped when the host window is destroyed (handled in wndproc
/// WM_NCDESTROY — kept simple for now: leak is acceptable since one host
/// is created at app startup).
struct HostData {
    player: PlayerSlot,
    drag: parking_lot::Mutex<Option<DragState>>,
    role: HostRole,
    /// True when the bottom of this window is the bottom of the video area.
    at_bottom: AtomicBool,
}

/// The main video window, or tile `n` of the video wall.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HostRole {
    Main,
    Tile(usize),
}

/**
 * Last pointer zone sent to the UI: 0 = away from the bottom edge, 1 = near
 * it, ZONE_UNKNOWN = not sent yet. Used to show the control bar in full
 * screen. All video windows share it, so moving from one tile to the next
 * sends a change only when the zone really changes.
 */
static POINTER_ZONE: AtomicU8 = AtomicU8::new(ZONE_UNKNOWN);

const ZONE_UNKNOWN: u8 = 2;
/// Height of the strip at the bottom of the video that reveals the controls.
const BOTTOM_ZONE_PX: i32 = 96;

struct DragState {
    /// Position where the button went down (client coords).
    anchor: (i32, i32),
    /// Last cursor position seen, used to compute incremental pan deltas.
    last: (i32, i32),
    /// True if Ctrl was held at button-down — gesture is pan, not click.
    pan: bool,
}

const CLICK_THRESHOLD_PX: i32 = 4;

unsafe fn host_data(hwnd: HWND) -> Option<&'static HostData> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if p == 0 {
        None
    } else {
        Some(&*(p as *const HostData))
    }
}

fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    (r.right - r.left, r.bottom - r.top)
}

fn loword_signed(l: usize) -> i32 {
    ((l & 0xFFFF) as i16) as i32
}
fn hiword_signed(l: usize) -> i32 {
    (((l >> 16) & 0xFFFF) as i16) as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let data = host_data(hwnd);

    match msg {
        WM_LBUTTONDOWN => {
            if let Some(d) = data {
                let x = loword_signed(l.0 as usize);
                let y = hiword_signed(l.0 as usize);
                *d.drag.lock() = Some(DragState {
                    anchor: (x, y),
                    last: (x, y),
                    pan: false,
                });
                let _ = SetCapture(hwnd);
                let _ = SetFocus(hwnd);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if let Some(d) = data {
                let drag = d.drag.lock().take();
                let _ = ReleaseCapture();
                if let Some(DragState { anchor, last, pan }) = drag {
                    if !pan {
                        let dx = (last.0 - anchor.0).abs();
                        let dy = (last.1 - anchor.1).abs();
                        if dx <= CLICK_THRESHOLD_PX && dy <= CLICK_THRESHOLD_PX {
                            let player = d.player.read().as_ref().cloned();
                            if let Some(p) = player {
                                match d.role {
                                    HostRole::Main => {
                                        let _ = p.toggle_play_pause();
                                    }
                                    HostRole::Tile(i) => crate::wall_select(&p.app_handle(), i),
                                }
                            }
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            if let Some(d) = data {
                let x = loword_signed(l.0 as usize);
                let y = hiword_signed(l.0 as usize);
                *d.drag.lock() = Some(DragState {
                    anchor: (x, y),
                    last: (x, y),
                    pan: true,
                });
                let _ = SetCapture(hwnd);
                let _ = SetFocus(hwnd);
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            if let Some(d) = data {
                *d.drag.lock() = None;
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if let Some(d) = data {
                let y = hiword_signed(l.0 as usize);
                let (_, ch) = client_size(hwnd);
                let zone =
                    (d.at_bottom.load(Ordering::Relaxed) && y >= ch - BOTTOM_ZONE_PX) as u8;
                if POINTER_ZONE.swap(zone, Ordering::Relaxed) != zone {
                    if let Some(p) = d.player.read().as_ref() {
                        let _ = p.app_handle().emit("video-pointer", zone == 1);
                    }
                }
                let mut drag_guard = d.drag.lock();
                if let Some(state) = drag_guard.as_mut() {
                    let x = loword_signed(l.0 as usize);
                    let y = hiword_signed(l.0 as usize);
                    let (lx, ly) = state.last;
                    state.last = (x, y);
                    if state.pan {
                        let dx = (x - lx) as f64;
                        let dy = (y - ly) as f64;
                        drop(drag_guard);
                        if let Some(p) = d.player.read().as_ref() {
                            p.pan_by_pixels(dx, dy);
                        }
                    }
                }
            }
        }
        WM_KEYDOWN => {
            // VK codes: SPACE=0x20, LEFT=0x25, RIGHT=0x27, '0'=0x30,
            // 'A'=0x41, 'B'=0x42, 'C'=0x43, 'R'=0x52.
            // 'F'=0x46 / F11=0x7A toggle full screen, ESC=0x1B leaves it.
            // 'N'=0x4E / PAGE DOWN=0x22 next video, 'P'=0x50 / PAGE UP=0x21 previous.
            let vk = w.0 as u32;
            if let Some(d) = data {
                let player = d.player.read().as_ref().cloned();
                if let (Some(p), HostRole::Tile(_)) = (player.as_ref(), d.role) {
                    if let Some(r) = tile_key(p, vk) {
                        return r;
                    }
                } else if let Some(p) = player {
                    match vk {
                        0x20 => {
                            let _ = p.toggle_play_pause();
                            return LRESULT(0);
                        }
                        0x30 | 0x52 => {
                            p.reset_view();
                            return LRESULT(0);
                        }
                        0x41 => {
                            let _ = p.set_loop_a();
                            return LRESULT(0);
                        }
                        0x42 => {
                            let _ = p.set_loop_b();
                            return LRESULT(0);
                        }
                        0x43 => {
                            p.clear_loop();
                            return LRESULT(0);
                        }
                        0x4E | 0x22 | 0x50 | 0x21 => {
                            let step = if vk == 0x4E || vk == 0x22 { 1 } else { -1 };
                            let _ = p.load_sibling(step);
                            return LRESULT(0);
                        }
                        0x46 | 0x7A | 0x1B => {
                            // Run off the UI thread to avoid re-entering the event loop.
                            let app = p.app_handle();
                            let target = if vk == 0x1B { Some(false) } else { None };
                            std::thread::spawn(move || crate::apply_fullscreen(&app, target));
                            return LRESULT(0);
                        }
                        0x25 | 0x27 => {
                            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                            let step = if ctrl { 1.0 } else if shift { 20.0 } else { 5.0 };
                            let delta = if vk == 0x25 { -step } else { step };
                            let _ = p.seek_relative(delta);
                            return LRESULT(0);
                        }
                        _ => {}
                    }
                }
            }
        }
        WM_MOUSEWHEEL => {
            if let Some(d) = data {
                // WM_MOUSEWHEEL coords are SCREEN coords, not client.
                let sx = loword_signed(l.0 as usize);
                let sy = hiword_signed(l.0 as usize);
                let mut pt = POINT { x: sx, y: sy };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let delta = (((w.0 >> 16) & 0xFFFF) as i16) as f64 / WHEEL_DELTA as f64;
                // Ctrl modifier (low word of wParam) → finer zoom steps.
                let ctrl_down = (w.0 & 0x0008) != 0; // MK_CONTROL
                let step = if ctrl_down { 0.05 } else { 0.15 };
                let (cw, ch) = client_size(hwnd);
                if let Some(p) = d.player.read().as_ref() {
                    p.nudge_zoom(delta * step, pt.x as f64, pt.y as f64, cw as f64, ch as f64);
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}

/**
 * Keys on a video wall tile. Play, pause and seek act on all tiles; zoom
 * reset acts on this tile. Returns None for keys the wall does not use.
 */
unsafe fn tile_key(p: &Arc<Player>, vk: u32) -> Option<LRESULT> {
    let app = p.app_handle();
    match vk {
        0x20 => crate::wall_toggle_play(&app),
        0x30 | 0x52 => p.reset_view(),
        0x25 | 0x27 => {
            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let step = if ctrl { 1.0 } else if shift { 20.0 } else { 5.0 };
            crate::wall_seek_relative(&app, if vk == 0x25 { -step } else { step });
        }
        0x46 | 0x7A | 0x1B => {
            let target = if vk == 0x1B { Some(false) } else { None };
            std::thread::spawn(move || crate::apply_fullscreen(&app, target));
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

fn ensure_class_registered() {
    CLASS_REGISTERED.get_or_init(|| unsafe {
        let class_name = wide(CLASS_NAME);
        let hinstance = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance.into(),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hIconSm: HICON::default(),
        };
        let _atom = RegisterClassExW(&wc);
    });
}

pub struct VideoHost {
    hwnd: HWND,
    data: *const HostData,
    player_slot: PlayerSlot,
    // Kept alive so RegisterDragDrop's reference stays valid (also AddRef'd by OS).
    _drop_target: IDropTarget,
}

impl VideoHost {
    pub fn create(parent: isize, role: HostRole) -> Result<Self, String> {
        ensure_class_registered();
        let class_name = wide(CLASS_NAME);
        let title = wide("");
        let parent_hwnd = HWND(parent as *mut _);
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                16,
                16,
                parent_hwnd,
                HMENU::default(),
                hinstance,
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e:?}"))?
        };

        let player_slot: PlayerSlot = Arc::new(parking_lot::RwLock::new(None));

        let data = Box::into_raw(Box::new(HostData {
            player: player_slot.clone(),
            drag: parking_lot::Mutex::new(None),
            role,
            at_bottom: AtomicBool::new(true),
        })) as *const HostData;

        let drop_target: IDropTarget = VideoDropTarget {
            player: player_slot.clone(),
            hwnd: hwnd.0 as isize,
            role,
        }
        .into();

        unsafe {
            // OleInitialize is reference-counted and safe to call multiple times;
            // Tauri's webview already initializes COM/OLE on this thread, but be defensive.
            let _ = OleInitialize(None);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as isize);
            RegisterDragDrop(hwnd, &drop_target)
                .map_err(|e| format!("RegisterDragDrop failed: {e:?}"))?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }

        Ok(Self {
            hwnd,
            data,
            player_slot,
            _drop_target: drop_target,
        })
    }

    pub fn hwnd_isize(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn focus_self(&self) {
        unsafe {
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn set_geometry(&self, x: i32, y: i32, width: i32, height: i32) {
        unsafe {
            let _ = MoveWindow(self.hwnd, x, y, width.max(1), height.max(1), true);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Hide the native video window so webview overlays (e.g. the About
    /// dialog) are not covered by it.
    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOW } else { SW_HIDE });
        }
    }

    /// Forget the last pointer zone so the next mouse move is always sent.
    pub fn reset_pointer_zone() {
        POINTER_ZONE.store(ZONE_UNKNOWN, Ordering::Relaxed);
    }

    /// Set whether the bottom of this window is the bottom of the video area.
    pub fn set_at_bottom(&self, at_bottom: bool) {
        unsafe { &*self.data }
            .at_bottom
            .store(at_bottom, Ordering::Relaxed);
    }

    pub fn attach_player(&self, player: Arc<Player>) {
        *self.player_slot.write() = Some(player);
    }
}

#[implement(IDropTarget)]
struct VideoDropTarget {
    player: PlayerSlot,
    /// HWND of the video host, used to grab focus after a successful drop
    /// so subsequent keyboard input goes to our wndproc.
    hwnd: isize,
    role: HostRole,
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for VideoDropTarget_Impl {
    fn DragEnter(
        &self,
        pDataObj: Option<&IDataObject>,
        _grfKeyState: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdwEffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            *pdwEffect = if data_has_files(pDataObj) {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfKeyState: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdwEffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            if (*pdwEffect).0 == 0 {
                *pdwEffect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        pDataObj: Option<&IDataObject>,
        _grfKeyState: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdwEffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            *pdwEffect = DROPEFFECT_COPY;
            let paths = file_paths(pDataObj);
            let player = self.player.read().as_ref().cloned();
            if let (Some(p), false) = (player, paths.is_empty()) {
                let videos = crate::player::video_paths(&paths);
                if videos.len() > 1 {
                    // Several videos: show them all on a video wall.
                    crate::open_wall(&p.app_handle(), videos);
                } else {
                    let path = videos.into_iter().next().unwrap_or_else(|| paths[0].clone());
                    match self.role {
                        HostRole::Main => {
                            let _ = p.load(&path);
                        }
                        HostRole::Tile(i) => crate::wall_replace(&p.app_handle(), i, &path),
                    }
                    // Take keyboard focus so the shortcut keys work at once.
                    let _ = SetFocus(HWND(self.hwnd as *mut _));
                }
            }
        }
        Ok(())
    }
}

fn drop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn data_has_files(data: Option<&IDataObject>) -> bool {
    let Some(d) = data else { return false };
    d.QueryGetData(&drop_format()).is_ok()
}

/// All file paths in a drop, in the order the shell gives them.
unsafe fn file_paths(data: Option<&IDataObject>) -> Vec<String> {
    let Some(d) = data else { return Vec::new() };
    let Ok(medium) = d.GetData(&drop_format()) else {
        return Vec::new();
    };
    let hdrop = HDROP(medium.u.hGlobal.0 as *mut _);
    // Index 0xFFFFFFFF asks for the number of files.
    let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
    let mut paths = Vec::new();
    for i in 0..count {
        let needed = DragQueryFileW(hdrop, i, None) as usize;
        let mut buf = vec![0u16; needed + 1];
        let n = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
        if n > 0 {
            paths.push(String::from_utf16_lossy(&buf[..n]));
        }
    }
    DragFinish(hdrop);
    paths
}

unsafe impl Send for VideoHost {}
unsafe impl Sync for VideoHost {}
