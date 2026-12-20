#![cfg(windows)]
/**
 * Video wall: up to WALL_MAX videos at once, each in its own tile. A tile
 * is a native child window with its own mpv player, like the main video.
 * The UI works out where each tile goes and sends the rectangles here.
 *
 * Play, pause, seek and speed act on all tiles. Only the selected tile
 * plays sound. Every tile loops its video.
 *
 * The wall is a list of entries (a video and the tile that plays it). A
 * reorder moves entries, not videos, so no video restarts. Tiles that no
 * entry uses stay in the pool and are used again, so mpv is not started
 * and shut down each time.
 */
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::player::Player;
use crate::video_host::{HostRole, VideoHost};

/// The most videos a wall holds. Each video decodes on its own, so more would slow most PCs.
pub const WALL_MAX: usize = 16;

struct Tile {
    host: Arc<VideoHost>,
    player: Arc<Player>,
}

/// One video on the wall and the pool tile that plays it.
struct Entry {
    path: String,
    tile: usize,
}

/// One tile's rectangle in physical pixels, relative to the window's client area.
#[derive(Deserialize)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Default, Clone, Serialize)]
pub struct WallState {
    pub active: bool,
    /// True after Close: the list stays, but the single player shows.
    pub closed: bool,
    /// The full path of each video, in wall order.
    pub paths: Vec<String>,
    /// Place in wall order of the video that plays sound.
    pub selected: usize,
    pub fill: bool,
    pub playing: bool,
    /// Position and length of the selected video.
    pub position: f64,
    pub duration: f64,
    pub speed: f64,
    pub zoom: f64,
}

pub struct Wall {
    parent_hwnd: isize,
    tiles: Vec<Tile>,
    entries: Vec<Entry>,
    /// Pool index of the tile that plays sound.
    selected_tile: usize,
    volume: f64,
    fill: bool,
    /// False while a dialog covers the video area.
    visible: bool,
    /// False after Close: the list stays, but the single player shows.
    shown: bool,
}

impl Wall {
    pub fn new(parent_hwnd: isize) -> Self {
        Self {
            parent_hwnd,
            tiles: Vec::new(),
            entries: Vec::new(),
            selected_tile: 0,
            volume: 100.0,
            fill: false,
            visible: true,
            shown: false,
        }
    }

    /// The wall shows when it is not closed and has at least one video.
    pub fn is_active(&self) -> bool {
        self.shown && !self.entries.is_empty()
    }

    /// Go back to the single player. The videos pause and stay in the list.
    pub fn close(&mut self) {
        self.pause();
        self.shown = false;
        self.apply_visibility();
    }

    /// Show the wall again after Close, and play its videos.
    pub fn reopen(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.shown = true;
        self.apply_visibility();
        self.play();
    }

    /// The tiles in wall order.
    fn live(&self) -> impl Iterator<Item = &Tile> {
        self.entries.iter().map(|e| &self.tiles[e.tile])
    }

    /// A tile that no entry uses. Makes a new one when the pool has none.
    fn free_tile(&mut self, app: &AppHandle) -> anyhow::Result<usize> {
        if let Some(i) = (0..self.tiles.len()).find(|i| !self.entries.iter().any(|e| e.tile == *i)) {
            return Ok(i);
        }
        let index = self.tiles.len();
        let host = Arc::new(
            VideoHost::create(self.parent_hwnd, HostRole::Tile(index))
                .map_err(|e| anyhow::anyhow!("tile window: {e}"))?,
        );
        let player = Arc::new(Player::new_tile(app.clone(), host.hwnd_isize())?);
        host.attach_player(player.clone());
        self.tiles.push(Tile { host, player });
        Ok(index)
    }

    /// Add `paths` to the end of the wall, up to WALL_MAX videos in all.
    pub fn add(&mut self, app: &AppHandle, paths: Vec<String>) -> anyhow::Result<()> {
        let was_empty = self.entries.is_empty();
        if !self.shown {
            /* Adding to a closed wall shows it again. */
            self.reopen();
            self.shown = true;
        }
        let room = WALL_MAX.saturating_sub(self.entries.len());
        for path in paths.into_iter().take(room) {
            let tile = self.free_tile(app)?;
            let t = &self.tiles[tile];
            t.player.reset_view();
            t.player.set_fill(self.fill);
            t.player.set_muted(true);
            t.player.set_volume(self.volume)?;
            t.player.load(&path)?;
            self.entries.push(Entry { path, tile });
        }
        if was_empty {
            if let Some(first) = self.entries.first() {
                self.selected_tile = first.tile;
            }
        }
        self.apply_audio();
        self.apply_visibility();
        Ok(())
    }

    /// Take the video at `index` (wall order) off the wall.
    pub fn remove(&mut self, index: usize) {
        if index >= self.entries.len() {
            return;
        }
        let entry = self.entries.remove(index);
        let _ = self.tiles[entry.tile].player.stop();
        if entry.tile == self.selected_tile {
            if let Some(first) = self.entries.first() {
                self.selected_tile = first.tile;
            }
        }
        self.apply_audio();
        self.apply_visibility();
    }

    /// Move the video at `from` to place `to` (wall order).
    pub fn move_entry(&mut self, from: usize, to: usize) {
        if from >= self.entries.len() || to >= self.entries.len() || from == to {
            return;
        }
        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
    }

    /// Take all videos off the wall.
    pub fn clear(&mut self) {
        for entry in self.entries.drain(..) {
            let _ = self.tiles[entry.tile].player.stop();
        }
        self.apply_visibility();
    }

    /// Put a different video in the tile with pool index `tile`.
    pub fn replace(&mut self, tile: usize, path: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.tile == tile) {
            if self.tiles[tile].player.load(path).is_ok() {
                entry.path = path.to_string();
            }
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.apply_visibility();
    }

    fn apply_visibility(&self) {
        for (i, tile) in self.tiles.iter().enumerate() {
            let used = self.entries.iter().any(|e| e.tile == i);
            tile.host.set_visible(self.visible && self.shown && used);
        }
    }

    /// Only the selected tile plays sound.
    fn apply_audio(&self) {
        for entry in &self.entries {
            self.tiles[entry.tile]
                .player
                .set_muted(entry.tile != self.selected_tile);
        }
    }

    /// Move each tile to its cell, in wall order. A tile whose bottom is the
    /// lowest bottom can show the control bar in full screen.
    pub fn set_layout(&self, cells: &[Cell]) {
        let bottom = cells.iter().map(|c| c.y + c.height).max().unwrap_or(0);
        for (tile, cell) in self.live().zip(cells) {
            tile.host.set_geometry(cell.x, cell.y, cell.width, cell.height);
            tile.host.set_at_bottom(cell.y + cell.height >= bottom);
        }
    }

    /// Select the tile with pool index `tile`: it plays sound, the others are muted.
    pub fn select_tile(&mut self, tile: usize) {
        if !self.entries.iter().any(|e| e.tile == tile) {
            return;
        }
        self.selected_tile = tile;
        self.apply_audio();
        self.tiles[tile].host.focus_self();
    }

    /// Select the video at `index` (wall order).
    pub fn select(&mut self, index: usize) {
        if let Some(tile) = self.entries.get(index).map(|e| e.tile) {
            self.selected_tile = tile;
            self.apply_audio();
        }
    }

    pub fn set_volume(&mut self, volume: f64) -> anyhow::Result<()> {
        for tile in self.live() {
            tile.player.set_volume(volume)?;
        }
        self.volume = volume;
        Ok(())
    }

    pub fn set_fill(&mut self, fill: bool) {
        self.fill = fill;
        for tile in self.live() {
            tile.player.set_fill(fill);
        }
    }

    fn any_playing(&self) -> bool {
        self.live().any(|t| !t.player.is_paused())
    }

    /// Pause all tiles when any tile plays; else play all tiles.
    pub fn toggle_play(&self) {
        if self.any_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn play(&self) {
        for tile in self.live() {
            let _ = tile.player.play();
        }
    }

    pub fn pause(&self) {
        for tile in self.live() {
            let _ = tile.player.pause();
        }
    }

    /// Seek every tile to the same fraction (0 to 1) of its own video.
    pub fn seek_fraction(&self, fraction: f64) {
        for tile in self.live() {
            let _ = tile.player.seek_fraction(fraction);
        }
    }

    pub fn seek_relative(&self, delta: f64) {
        for tile in self.live() {
            let _ = tile.player.seek_relative(delta);
        }
    }

    pub fn set_speed(&self, speed: f64) {
        for tile in self.live() {
            let _ = tile.player.set_speed(speed);
        }
    }

    pub fn reset_view(&self) {
        for tile in self.live() {
            tile.player.reset_view();
        }
    }

    pub fn state(&self) -> WallState {
        let selected = self
            .entries
            .iter()
            .position(|e| e.tile == self.selected_tile)
            .unwrap_or(0);
        let sel = self
            .entries
            .get(selected)
            .map(|e| self.tiles[e.tile].player.snapshot());
        WallState {
            active: self.is_active(),
            closed: !self.shown,
            paths: self.entries.iter().map(|e| e.path.clone()).collect(),
            selected,
            fill: self.fill,
            playing: self.any_playing(),
            position: sel.as_ref().map(|s| s.position).unwrap_or(0.0),
            duration: sel.as_ref().map(|s| s.duration).unwrap_or(0.0),
            speed: sel.as_ref().map(|s| s.speed).unwrap_or(1.0),
            zoom: sel.as_ref().map(|s| s.zoom).unwrap_or(1.0),
        }
    }
}
