mod player;
mod updater;
#[cfg(windows)]
mod video_host;
#[cfg(windows)]
mod wall;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tauri::{
    menu::{Menu, MenuItem, Submenu},
    Emitter, Manager, State,
};

use player::{Player, PlayerState};

#[cfg(windows)]
use video_host::{HostRole, VideoHost};
#[cfg(windows)]
use wall::{Cell, Wall, WallState};

struct AppState {
    player: Mutex<Option<Arc<Player>>>,
    #[cfg(windows)]
    host: Mutex<Option<Arc<VideoHost>>>,
    #[cfg(windows)]
    wall: Mutex<Option<Wall>>,
    /// False while a dialog covers the video area.
    video_visible: AtomicBool,
}

/**
 * Show the main video window only when no dialog covers it and the video
 * wall is closed. The wall shows or hides its own tiles.
 */
#[cfg(windows)]
fn apply_visibility(state: &AppState) {
    let visible = state.video_visible.load(Ordering::Relaxed);
    let wall_active = {
        let mut wall = state.wall.lock();
        if let Some(w) = wall.as_mut() {
            w.set_visible(visible);
        }
        wall.as_ref().map(|w| w.is_active()).unwrap_or(false)
    };
    if let Some(host) = state.host.lock().as_ref() {
        host.set_visible(visible && !wall_active);
    }
}

/// Run `f` on the video wall, when the app has one.
#[cfg(windows)]
fn with_wall<R>(app: &tauri::AppHandle, f: impl FnOnce(&mut Wall) -> R) -> Option<R> {
    let state = app.state::<AppState>();
    let mut wall = state.wall.lock();
    wall.as_mut().map(f)
}

/// Add `paths` to the video wall. The main player pauses while the wall shows.
#[cfg(windows)]
pub(crate) fn open_wall(app: &tauri::AppHandle, paths: Vec<String>) {
    let state = app.state::<AppState>();
    if let Some(p) = state.player.lock().clone() {
        let _ = p.pause();
    }
    if let Some(Err(e)) = with_wall(app, |w| w.add(app, paths)) {
        eprintln!("add to wall: {e}");
    }
    apply_visibility(&state);
}

/// Select the tile with pool index `tile` (from a click on the tile).
#[cfg(windows)]
pub(crate) fn wall_select(app: &tauri::AppHandle, tile: usize) {
    with_wall(app, |w| w.select_tile(tile));
}

#[cfg(windows)]
pub(crate) fn wall_toggle_play(app: &tauri::AppHandle) {
    with_wall(app, |w| w.toggle_play());
}

#[cfg(windows)]
pub(crate) fn wall_seek_relative(app: &tauri::AppHandle, delta: f64) {
    with_wall(app, |w| w.seek_relative(delta));
}

#[cfg(windows)]
pub(crate) fn wall_replace(app: &tauri::AppHandle, index: usize, path: &str) {
    with_wall(app, |w| w.replace(index, path));
}

#[cfg(windows)]
#[tauri::command]
fn open_video_wall(paths: Vec<String>, app: tauri::AppHandle) {
    open_wall(&app, player::video_paths(&paths));
}

#[cfg(windows)]
#[tauri::command]
fn close_video_wall(app: tauri::AppHandle, state: State<'_, AppState>) {
    with_wall(&app, |w| w.close());
    apply_visibility(&state);
    if let Some(host) = state.host.lock().as_ref() {
        host.focus_self();
    }
}

/// Show the wall again after Close. The main player pauses.
#[cfg(windows)]
#[tauri::command]
fn reopen_video_wall(app: tauri::AppHandle, state: State<'_, AppState>) {
    if let Some(p) = state.player.lock().clone() {
        let _ = p.pause();
    }
    with_wall(&app, |w| w.reopen());
    apply_visibility(&state);
}

/// Take all videos off the wall.
#[cfg(windows)]
#[tauri::command]
fn clear_video_wall(app: tauri::AppHandle, state: State<'_, AppState>) {
    with_wall(&app, |w| w.clear());
    apply_visibility(&state);
}

#[cfg(windows)]
#[tauri::command]
fn set_wall_layout(cells: Vec<Cell>, app: tauri::AppHandle) {
    with_wall(&app, |w| w.set_layout(&cells));
}

/// Select the video at `index` in wall order (from the wall panel).
#[cfg(windows)]
#[tauri::command]
fn select_wall_tile(index: usize, app: tauri::AppHandle) {
    with_wall(&app, |w| w.select(index));
}

/// Take the video at `index` off the wall. The single player shows again
/// when the wall has no videos.
#[cfg(windows)]
#[tauri::command]
fn wall_remove(index: usize, app: tauri::AppHandle, state: State<'_, AppState>) {
    with_wall(&app, |w| w.remove(index));
    apply_visibility(&state);
}

#[cfg(windows)]
#[tauri::command]
fn wall_move(from: usize, to: usize, app: tauri::AppHandle) {
    with_wall(&app, |w| w.move_entry(from, to));
}

#[cfg(windows)]
#[tauri::command]
fn wall_play_pause(app: tauri::AppHandle) {
    wall_toggle_play(&app);
}

#[cfg(windows)]
#[tauri::command]
fn wall_seek(fraction: f64, app: tauri::AppHandle) {
    with_wall(&app, |w| w.seek_fraction(fraction));
}

#[cfg(windows)]
#[tauri::command]
fn wall_seek_by(delta: f64, app: tauri::AppHandle) {
    wall_seek_relative(&app, delta);
}

#[cfg(windows)]
#[tauri::command]
fn wall_set_speed(speed: f64, app: tauri::AppHandle) {
    with_wall(&app, |w| w.set_speed(speed));
}

#[cfg(windows)]
#[tauri::command]
fn wall_reset_view(app: tauri::AppHandle) {
    with_wall(&app, |w| w.reset_view());
}

#[cfg(windows)]
#[tauri::command]
fn wall_set_fill(fill: bool, app: tauri::AppHandle) {
    with_wall(&app, |w| w.set_fill(fill));
}

#[cfg(windows)]
#[tauri::command]
fn get_wall_state(app: tauri::AppHandle) -> WallState {
    with_wall(&app, |w| w.state()).unwrap_or_default()
}

#[tauri::command]
fn get_volume(state: State<'_, AppState>) -> Result<f64, String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.volume().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_volume(volume: u8, state: State<'_, AppState>) -> Result<(), String> {
    let volume = f64::from(volume.min(100));
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_volume(volume).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if let Some(wall) = state.wall.lock().as_mut() {
        wall.set_volume(volume).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn load_file(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.load(&path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        if let Some(host) = state.host.lock().as_ref() {
            host.focus_self();
        }
    }
    Ok(())
}

#[tauri::command]
fn play(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.play().map_err(|e| e.to_string())
}

#[tauri::command]
fn pause(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.pause().map_err(|e| e.to_string())
}

#[tauri::command]
fn seek(seconds: f64, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.seek(seconds).map_err(|e| e.to_string())
}

#[tauri::command]
fn reset_view(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.reset_view();
    Ok(())
}

#[tauri::command]
fn toggle_play_pause(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.toggle_play_pause().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_speed(speed: f64, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_speed(speed).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_loop_a(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_loop_a().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_loop_b(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_loop_b().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_loop_point(which: String, seconds: f64, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_loop_point(&which, seconds).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_loop(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.clear_loop();
    Ok(())
}

#[tauri::command]
fn toggle_loop_file(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.toggle_loop_file().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_play_next(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.set_play_next(enabled);
    Ok(())
}

#[tauri::command]
fn load_sibling(step: isize, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.load_sibling(step).map_err(|e| e.to_string())
}

#[tauri::command]
fn stop(state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.stop().map_err(|e| e.to_string())
}

#[tauri::command]
fn seek_relative(delta: f64, state: State<'_, AppState>) -> Result<(), String> {
    let player = state.player.lock().clone().ok_or("player not ready")?;
    player.seek_relative(delta).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_state(state: State<'_, AppState>) -> PlayerState {
    state
        .player
        .lock()
        .as_ref()
        .map(|p| p.snapshot())
        .unwrap_or_default()
}

#[cfg(windows)]
#[tauri::command]
fn set_video_region(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if let Some(host) = state.host.lock().as_ref() {
        host.set_geometry(x, y, width, height);
    }
    Ok(())
}

#[cfg(windows)]
#[tauri::command]
fn set_video_visible(visible: bool, state: State<'_, AppState>) {
    state.video_visible.store(visible, Ordering::Relaxed);
    apply_visibility(&state);
}

#[cfg(not(windows))]
#[tauri::command]
fn set_video_visible(_visible: bool) {}

/**
 * Enter or leave full screen; `None` toggles. The menu bar is hidden in
 * full screen so the video can fill the whole display. Emits
 * "fullscreen-changed" so the UI can hide or show its control bar.
 */
pub(crate) fn apply_fullscreen(app: &tauri::AppHandle, fullscreen: Option<bool>) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let current = win.is_fullscreen().unwrap_or(false);
    let target = fullscreen.unwrap_or(!current);
    if target == current {
        return;
    }
    if target {
        let _ = win.hide_menu();
        let _ = win.set_fullscreen(true);
    } else {
        let _ = win.set_fullscreen(false);
        let _ = win.show_menu();
    }
    #[cfg(windows)]
    VideoHost::reset_pointer_zone();
    let _ = app.emit("fullscreen-changed", target);
}

#[tauri::command]
fn toggle_fullscreen(app: tauri::AppHandle) {
    apply_fullscreen(&app, None);
}

#[tauri::command]
fn set_fullscreen(fullscreen: bool, app: tauri::AppHandle) {
    apply_fullscreen(&app, Some(fullscreen));
}

#[cfg(not(windows))]
#[tauri::command]
fn set_video_region(
    _x: i32,
    _y: i32,
    _width: i32,
    _height: i32,
    _state: State<'_, AppState>,
) -> Result<(), String> {
    Err("PlayerSage currently supports Windows only.".into())
}

/// The command-line arguments that are real file paths.
/// Skips argv[0] (the exe) and any --flag style args.
fn file_args() -> Vec<String> {
    std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-') && std::path::Path::new(a).is_file())
        .collect()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Do not restore full screen on the next launch.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        & !tauri_plugin_window_state::StateFlags::FULLSCREEN,
                )
                .build(),
        )
        .manage(AppState {
            player: Mutex::new(None),
            #[cfg(windows)]
            host: Mutex::new(None),
            #[cfg(windows)]
            wall: Mutex::new(None),
            video_visible: AtomicBool::new(true),
        })
        .setup(|app| {
            // File and Help menus. The UI does the work for each item.
            let handle = app.handle();
            let open = MenuItem::with_id(handle, "open", "Open Video…", true, Some("CmdOrCtrl+O"))?;
            let open_wall_item = MenuItem::with_id(
                handle,
                "open-wall",
                "Add Videos to Wall…",
                true,
                Some("CmdOrCtrl+Shift+O"),
            )?;
            let close_wall = MenuItem::with_id(
                handle,
                "close-wall",
                "Close Video Wall",
                true,
                Some("CmdOrCtrl+W"),
            )?;
            let file = Submenu::with_items(handle, "File", true, &[&open, &open_wall_item, &close_wall])?;
            let about = MenuItem::with_id(handle, "about", "About Player Sage", true, None::<&str>)?;
            let help = Submenu::with_items(handle, "Help", true, &[&about])?;
            let menu = Menu::with_items(handle, &[&file, &help])?;
            app.set_menu(menu)?;
            app.on_menu_event(|app, event| {
                let _ = match event.id().as_ref() {
                    "about" => app.emit("show-about", ()),
                    "open" => app.emit("menu-open", ()),
                    "open-wall" => app.emit("menu-open-wall", ()),
                    "close-wall" => app.emit("menu-close-wall", ()),
                    _ => Ok(()),
                };
            });
            #[cfg(windows)]
            {
                let main = app
                    .get_webview_window("main")
                    .ok_or("no main window")?;
                let parent_hwnd = main.hwnd()?.0 as isize;

                let host = Arc::new(VideoHost::create(parent_hwnd, HostRole::Main).map_err(|e| {
                    Box::<dyn std::error::Error>::from(format!("video host: {e}"))
                })?);
                let host_hwnd = host.hwnd_isize();

                let player = Arc::new(
                    Player::new(app.handle().clone(), host_hwnd)
                        .map_err(|e| Box::<dyn std::error::Error>::from(format!("player: {e}")))?,
                );

                host.attach_player(player.clone());

                // If the app was launched with a file path (e.g. via Windows
                // "Open with…" / file association), load it immediately.
                let files = file_args();
                let videos = player::video_paths(&files);
                if videos.len() > 1 {
                    // Several videos (for example from Explorer): open a video wall.
                    let app = app.handle().clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        let main = app.clone();
                        let _ = main.run_on_main_thread(move || open_wall(&app, videos));
                    });
                } else if let Some(path) = files.into_iter().next() {
                    let p = player.clone();
                    let h = host.clone();
                    // Defer slightly so the webview has a chance to report
                    // geometry before mpv tries to render — without this, the
                    // first frame can appear in a tiny default-sized child.
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        let _ = p.load(&path);
                        h.focus_self();
                    });
                }

                let state: State<'_, AppState> = app.state();
                *state.wall.lock() = Some(Wall::new(parent_hwnd));
                *state.host.lock() = Some(host);
                *state.player.lock() = Some(player);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_file,
            play,
            pause,
            seek,
            reset_view,
            toggle_play_pause,
            set_speed,
            get_volume,
            set_volume,
            set_loop_a,
            set_loop_b,
            set_loop_point,
            clear_loop,
            toggle_loop_file,
            set_play_next,
            load_sibling,
            stop,
            seek_relative,
            get_state,
            set_video_region,
            set_video_visible,
            toggle_fullscreen,
            set_fullscreen,
            open_video_wall,
            close_video_wall,
            reopen_video_wall,
            clear_video_wall,
            set_wall_layout,
            select_wall_tile,
            wall_remove,
            wall_move,
            wall_play_pause,
            wall_seek,
            wall_seek_by,
            wall_set_speed,
            wall_reset_view,
            wall_set_fill,
            get_wall_state,
            updater::check_for_update,
            updater::download_and_run_installer,
            updater::get_app_version
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
