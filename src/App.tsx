import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Download,
  FolderOpen,
  LayoutGrid,
  Maximize,
  Minimize,
  Pause,
  Play,
  Repeat,
  SkipBack,
  SkipForward,
  Square,
  X,
  ZoomIn,
} from "lucide-react";
import { AboutDialog } from "./components/AboutDialog";
import { VolumeControl } from "./components/VolumeControl";
import { WallPanel } from "./components/WallPanel";
import { Scrubber } from "./components/Scrubber";
import { checkForUpdate, type UpdateInfo } from "./lib/updater";
import { wallCells, wallGrid } from "./lib/wall";

type PlayerState = {
  loaded: boolean;
  playing: boolean;
  position: number;
  duration: number;
  path: string | null;
  zoom: number;
  speed: number;
  loop_a: number | null;
  loop_b: number | null;
  loop_file: boolean;
  play_next: boolean;
  stopped: boolean;
};

type WallState = {
  active: boolean;
  /** True after Close: the list stays, but the single player shows. */
  closed: boolean;
  /** Full path of each video, in wall order. */
  paths: string[];
  selected: number;
  fill: boolean;
  playing: boolean;
  position: number;
  duration: number;
  speed: number;
  zoom: number;
};

const NO_WALL: WallState = {
  active: false,
  closed: false,
  paths: [],
  selected: 0,
  fill: false,
  playing: false,
  position: 0,
  duration: 0,
  speed: 1,
  zoom: 1,
};

/** Space between the edge of a wall cell and its video, in CSS pixels. The selected cell's ring shows there. */
const WALL_INSET = 2;
const ROWS_KEY = "playersage.wallRows";
const FILL_KEY = "playersage.wallFill";

function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStored(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // ignore
  }
}

const SPEEDS: { value: number; label: string }[] = [
  { value: 0.125, label: "⅛" },
  { value: 0.25, label: "¼" },
  { value: 0.5, label: "½" },
  { value: 0.75, label: "¾" },
  { value: 1, label: "1×" },
];

const VIDEO_EXTENSIONS = ["mov", "mp4", "m4v", "mkv", "webm", "avi"];
const VIDEO_EXT = /\.(mov|mp4|m4v|mkv|webm|avi)$/i;

/** Add `paths` to the video wall, with the Fit or Fill setting the user picked last. */
async function addWallPaths(paths: string[]) {
  await invoke("wall_set_fill", { fill: readStored(FILL_KEY) === "1" }).catch(
    () => {},
  );
  await invoke("open_video_wall", { paths }).catch((e) =>
    console.error("open_video_wall failed:", e),
  );
}

function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0)
    return `${h}:${m.toString().padStart(2, "0")}:${s.toString().padStart(2, "0")}`;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

export default function App() {
  const videoRegionRef = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<PlayerState>({
    loaded: false,
    playing: false,
    position: 0,
    duration: 0,
    path: null,
    zoom: 1,
    speed: 1,
    loop_a: null,
    loop_b: null,
    loop_file: false,
    play_next: false,
    stopped: false,
  });
  const [aboutOpen, setAboutOpen] = useState(false);
  const [appVersion, setAppVersion] = useState("");
  const [startupUpdate, setStartupUpdate] = useState<UpdateInfo | null>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const [controlsShown, setControlsShown] = useState(false);
  const hideTimerRef = useRef<number | null>(null);
  const [wall, setWall] = useState<WallState>(NO_WALL);
  const wallRef = useRef(false);
  wallRef.current = wall.active;
  /** Rows the user asked for; null until they pick, then a near-square grid is used. */
  const [wallRows, setWallRows] = useState<number | null>(() => {
    const n = Number(readStored(ROWS_KEY));
    return Number.isFinite(n) && n >= 1 ? n : null;
  });
  const wallCount = wall.active ? wall.paths.length : 0;
  const [panelOpen, setPanelOpen] = useState(false);
  const rows = Math.min(
    Math.max(1, wallCount),
    Math.max(1, wallRows ?? Math.round(Math.sqrt(wallCount))),
  );
  const [regionSize, setRegionSize] = useState({ width: 0, height: 0 });
  const cells = wallCells(wallCount, rows, regionSize.width, regionSize.height);
  const layoutRef = useRef({ wallCount, rows });
  layoutRef.current = { wallCount, rows };

  const reportGeometry = useCallback(async () => {
    const el = videoRegionRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const scale = window.devicePixelRatio || 1;
    setRegionSize((old) =>
      old.width === rect.width && old.height === rect.height
        ? old
        : { width: rect.width, height: rect.height },
    );
    const { wallCount, rows } = layoutRef.current;
    if (wallCount > 0) {
      /* Whole pixels from the cell edges, so tiles never overlap. */
      const px = (v: number) => Math.round(v * scale);
      const tiles = wallCells(wallCount, rows, rect.width, rect.height).map(
        (c) => {
          const x = px(rect.left + c.x + WALL_INSET);
          const y = px(rect.top + c.y + WALL_INSET);
          return {
            x,
            y,
            width: px(rect.left + c.x + c.width - WALL_INSET) - x,
            height: px(rect.top + c.y + c.height - WALL_INSET) - y,
          };
        },
      );
      invoke("set_wall_layout", { cells: tiles }).catch(() => {});
      return;
    }
    const args = {
      x: Math.round(rect.left * scale),
      y: Math.round(rect.top * scale),
      width: Math.round(rect.width * scale),
      height: Math.round(rect.height * scale),
    };
    try {
      await invoke("set_video_region", args);
    } catch (e) {
      console.error("set_video_region failed:", e);
    }
  }, []);

  useEffect(() => {
    reportGeometry();
    const onResize = () => reportGeometry();
    window.addEventListener("resize", onResize);
    const obs = new ResizeObserver(onResize);
    if (videoRegionRef.current) obs.observe(videoRegionRef.current);
    const win = getCurrentWindow();
    const unlistenPromise = win.onResized(() => reportGeometry());
    return () => {
      window.removeEventListener("resize", onResize);
      obs.disconnect();
      unlistenPromise.then((un) => un());
    };
  }, [reportGeometry]);

  /* Lay the tiles out again when the wall opens, closes, or changes shape. */
  useEffect(() => {
    reportGeometry();
  }, [reportGeometry, wallCount, rows, wall.paths.join("\n")]);

  useEffect(() => {
    let cancelled = false;
    const tick = async () => {
      try {
        const [s, w] = await Promise.all([
          invoke<PlayerState>("get_state"),
          invoke<WallState>("get_wall_state"),
        ]);
        if (!cancelled) {
          setState(s);
          setWall(w);
        }
      } catch {
        // ignore
      }
    };
    const id = setInterval(tick, 100);
    tick();
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, []);

  useEffect(() => {
    const p = listen<PlayerState>("player-state", (e) => setState(e.payload));
    return () => {
      p.then((un) => un());
    };
  }, []);

  useEffect(() => {
    const webview = getCurrentWebview();
    const unlistenPromise = webview.onDragDropEvent((event) => {
      if (event.payload.type === "drop") {
        const paths = event.payload.paths;
        const videos = paths.filter((p) => VIDEO_EXT.test(p));
        if (videos.length > 1) {
          addWallPaths(videos);
          return;
        }
        const target = videos[0] ?? paths[0];
        if (target) {
          invoke("load_file", { path: target }).catch((e) =>
            console.error("load_file from drop failed:", e),
          );
        }
      }
    });
    return () => {
      unlistenPromise.then((un) => un());
    };
  }, []);

  useEffect(() => {
    // Ensure the webview captures keyboard events from the very first render
    // (otherwise the OS keyboard focus may sit on the main HWND with no
    // child claiming it, so neither our JS keydown handler nor the native
    // wndproc fires until the user manually clicks something).
    window.focus();
  }, []);

  useEffect(() => {
    invoke<string>("get_app_version")
      .then(setAppVersion)
      .catch(() => {});
  }, []);

  useEffect(() => {
    const p = listen("show-about", () => setAboutOpen(true));
    return () => {
      p.then((un) => un());
    };
  }, []);

  useEffect(() => {
    const p = listen<boolean>("fullscreen-changed", (e) => {
      setFullscreen(e.payload);
      setControlsShown(false);
    });
    return () => {
      p.then((un) => un());
    };
  }, []);

  /**
   * In full screen the control bar is hidden. The native video window
   * reports when the pointer moves near its bottom edge: show the bar then,
   * and hide it again shortly after the pointer moves away.
   */
  useEffect(() => {
    const p = listen<boolean>("video-pointer", (e) => {
      if (hideTimerRef.current !== null) {
        clearTimeout(hideTimerRef.current);
        hideTimerRef.current = null;
      }
      if (e.payload) {
        setControlsShown(true);
      } else {
        hideTimerRef.current = window.setTimeout(() => {
          hideTimerRef.current = null;
          setControlsShown(false);
        }, 600);
      }
    });
    return () => {
      p.then((un) => un());
    };
  }, []);

  /**
   * The native video window sits above the webview, so it would cover the
   * About dialog. Hide it while the dialog is open.
   */
  useEffect(() => {
    invoke("set_video_visible", { visible: !aboutOpen }).catch(() => {});
  }, [aboutOpen]);

  // Silent startup update check — fires once, results auto-populate the About dialog.
  useEffect(() => {
    let cancelled = false;
    checkForUpdate()
      .then((info) => {
        if (!cancelled && info) setStartupUpdate(info);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      // Only bail when the user is actually typing — not for range sliders,
      // checkboxes, or focused buttons, where shortcuts should still work.
      const typing =
        !!t &&
        (t.tagName === "TEXTAREA" ||
          t.isContentEditable ||
          (t.tagName === "INPUT" &&
            [
              "text",
              "search",
              "email",
              "url",
              "tel",
              "password",
              "number",
            ].includes((t as HTMLInputElement).type)));
      if (typing) return;
      if (wallRef.current) {
        /* On the video wall, play, pause and seek act on all videos. */
        if (e.code === "Space") {
          e.preventDefault();
          invoke("wall_play_pause").catch(() => {});
        } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          const step = e.ctrlKey ? 1 : e.shiftKey ? 20 : 5;
          invoke("wall_seek_by", {
            delta: e.key === "ArrowLeft" ? -step : step,
          }).catch(() => {});
        } else if (e.key === "0" || e.key.toLowerCase() === "r") {
          invoke("wall_reset_view").catch(() => {});
        } else if (e.key.toLowerCase() === "f" || e.key === "F11") {
          e.preventDefault();
          invoke("toggle_fullscreen").catch(() => {});
        } else if (e.key === "Escape") {
          invoke("set_fullscreen", { fullscreen: false }).catch(() => {});
        }
        return;
      }
      if (e.code === "Space") {
        e.preventDefault();
        invoke("toggle_play_pause").catch(() => {});
      } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault();
        const step = e.ctrlKey ? 1 : e.shiftKey ? 20 : 5;
        const delta = e.key === "ArrowLeft" ? -step : step;
        invoke("seek_relative", { delta }).catch(() => {});
      } else if (e.key === "0" || e.key.toLowerCase() === "r") {
        invoke("reset_view").catch(() => {});
      } else if (e.key.toLowerCase() === "a") {
        invoke("set_loop_a").catch(() => {});
      } else if (e.key.toLowerCase() === "b") {
        invoke("set_loop_b").catch(() => {});
      } else if (e.key.toLowerCase() === "c") {
        invoke("clear_loop").catch(() => {});
      } else if (e.key.toLowerCase() === "l") {
        invoke("toggle_loop_file").catch(() => {});
      } else if (e.key.toLowerCase() === "n" || e.key === "PageDown") {
        e.preventDefault();
        invoke("load_sibling", { step: 1 }).catch(() => {});
      } else if (e.key.toLowerCase() === "p" || e.key === "PageUp") {
        e.preventDefault();
        invoke("load_sibling", { step: -1 }).catch(() => {});
      } else if (e.key.toLowerCase() === "f" || e.key === "F11") {
        e.preventDefault();
        invoke("toggle_fullscreen").catch(() => {});
      } else if (e.key === "Escape") {
        invoke("set_fullscreen", { fullscreen: false }).catch(() => {});
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const openFile = async () => {
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: "Video", extensions: VIDEO_EXTENSIONS }],
    });
    if (typeof selected === "string") {
      if (wallRef.current) await closeWall();
      await invoke("load_file", { path: selected });
      await reportGeometry();
    }
  };

  const addToWall = async () => {
    const selected = await openDialog({
      multiple: true,
      title: "Add videos to the video wall",
      filters: [{ name: "Video", extensions: VIDEO_EXTENSIONS }],
    });
    if (Array.isArray(selected) && selected.length > 0) addWallPaths(selected);
  };

  const closeWall = () => invoke("close_video_wall").catch(() => {});

  const setFill = (fill: boolean) => {
    writeStored(FILL_KEY, fill ? "1" : "0");
    invoke("wall_set_fill", { fill }).catch(() => {});
  };

  const changeRows = (delta: number) => {
    const next = Math.min(Math.max(1, wallCount), Math.max(1, rows + delta));
    writeStored(ROWS_KEY, String(next));
    setWallRows(next);
  };

  /* Menu items in the native menu bar. */
  const openWall = () => {
    setPanelOpen(true);
    addToWall();
  };
  const closeAndHideWall = () => {
    setPanelOpen(false);
    closeWall();
  };
  /**
   * Wall button: show a closed wall again with its panel; else show or
   * hide the panel.
   */
  const toggleWall = () => {
    if (wall.closed && wall.paths.length > 0) {
      invoke("reopen_video_wall").catch(() => {});
      setPanelOpen(true);
    } else {
      setPanelOpen((o) => !o);
    }
  };
  const menuRef = useRef({ openFile, openWall, closeAndHideWall });
  menuRef.current = { openFile, openWall, closeAndHideWall };
  useEffect(() => {
    const subs = [
      listen("menu-open", () => menuRef.current.openFile()),
      listen("menu-open-wall", () => menuRef.current.openWall()),
      listen("menu-close-wall", () => menuRef.current.closeAndHideWall()),
    ];
    return () => {
      subs.forEach((p) => p.then((un) => un()));
    };
  }, []);

  /* On the video wall the bar shows the selected video and acts on all videos. */
  const onWall = wall.active;
  const playing = onWall ? wall.playing : state.playing;
  const position = onWall ? wall.position : state.position;
  const duration = onWall ? wall.duration : state.duration;
  const speed = onWall ? wall.speed : state.speed;
  const zoom = onWall ? wall.zoom : state.zoom;
  const loaded = onWall || state.loaded;
  const grid = wallGrid(wallCount, rows);

  const togglePlay = async () => {
    if (onWall) {
      await invoke("wall_play_pause");
      return;
    }
    if (!state.loaded && !state.stopped) return;
    if (state.playing) await invoke("pause");
    else await invoke("play");
  };

  return (
    <div className="h-full w-full flex flex-col bg-background text-foreground">
      <div className="flex-1 min-h-0 flex">
      <div
        ref={videoRegionRef}
        id="video-region"
        className="flex-1 min-w-0 min-h-0 bg-black relative flex items-center justify-center"
      >
        {!wall.active && !state.loaded && !state.stopped && (
          <div className="text-muted-foreground text-sm pointer-events-none">
            Open a video to begin
          </div>
        )}
        {wall.active && cells.length > 1 && cells[wall.selected] && (
          <div
            className="absolute rounded-sm bg-primary pointer-events-none"
            style={{
              left: cells[wall.selected].x,
              top: cells[wall.selected].y,
              width: cells[wall.selected].width,
              height: cells[wall.selected].height,
            }}
          />
        )}
      </div>
      {panelOpen && !fullscreen && (
        <WallPanel
          paths={wall.paths}
          selected={wall.selected}
          rows={rows}
          columns={grid.columns}
          fill={wall.fill}
          onAdd={addToWall}
          onRemove={(index) => invoke("wall_remove", { index }).catch(() => {})}
          onMove={(from, to) => invoke("wall_move", { from, to }).catch(() => {})}
          onSelect={(index) => invoke("select_wall_tile", { index }).catch(() => {})}
          onRows={changeRows}
          onFill={setFill}
          onCloseWall={closeAndHideWall}
          onClear={() => invoke("clear_video_wall").catch(() => {})}
          onClose={() => setPanelOpen(false)}
        />
      )}
      </div>

      <div
        className={
          "player-toolbar shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5 border-t border-border bg-card px-3 py-2 " +
          (onWall ? "wall-toolbar " : "") +
          (fullscreen && !controlsShown ? "hidden" : "flex")
        }
      >
        <div className="source-tools flex items-center gap-1">
          <button
            onClick={openFile}
            className="flex items-center gap-2 px-3 py-1.5 rounded-md bg-muted hover:bg-accent text-sm transition"
            aria-label="Open video"
            title="Open video"
          >
            <FolderOpen size={16} />
            <span className="source-label">Open</span>
          </button>

          <button
            onClick={toggleWall}
            className={
              "flex items-center gap-2 px-3 py-1.5 rounded-md text-sm transition " +
              (panelOpen
                ? "bg-primary text-primary-foreground hover:opacity-90"
                : "bg-muted hover:bg-accent")
            }
            aria-label="Video wall"
            aria-expanded={panelOpen}
            title={panelOpen ? "Hide the video wall panel" : "Show the video wall panel"}
          >
            <LayoutGrid size={16} />
            <span className="source-label">Wall</span>
          </button>
        </div>

        <div className="transport-tools flex items-center gap-1">
          {!onWall && (
            <button
              onClick={() => invoke("stop").catch(() => {})}
              disabled={!state.loaded}
              className="flex items-center justify-center w-9 h-9 rounded-md bg-muted hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
              title="Stop"
            >
              <Square size={14} />
            </button>
          )}

          <button
            onClick={togglePlay}
            disabled={!onWall && !state.loaded && !state.stopped}
            className="flex items-center justify-center w-9 h-9 rounded-md bg-primary text-primary-foreground hover:opacity-90 disabled:opacity-40 disabled:cursor-not-allowed transition"
            title={(playing ? "Pause" : "Play") + (onWall ? " all videos" : "")}
          >
            {playing ? <Pause size={16} /> : <Play size={16} />}
          </button>

          {!onWall && (
            <>
              <button
                onClick={() =>
                  invoke("load_sibling", { step: -1 }).catch(() => {})
                }
                disabled={!state.path}
                className="flex items-center justify-center w-8 h-9 rounded-md bg-muted hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
                title="Previous video in folder (P or Page Up)"
              >
                <SkipBack size={14} />
              </button>

              <button
                onClick={() =>
                  invoke("load_sibling", { step: 1 }).catch(() => {})
                }
                disabled={!state.path}
                className="flex items-center justify-center w-8 h-9 rounded-md bg-muted hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
                title="Next video in folder (N or Page Down)"
              >
                <SkipForward size={14} />
              </button>
            </>
          )}
        </div>

        <VolumeControl />

        <div className="player-timeline flex items-center gap-2">
          <span className="text-xs tabular-nums text-muted-foreground shrink-0 text-right">
            {formatTime(position)}
          </span>

          <Scrubber
            position={position}
            duration={duration}
            loopA={onWall ? null : state.loop_a}
            loopB={onWall ? null : state.loop_b}
            disabled={!loaded}
            onSeek={
              onWall
                ? (t) =>
                    invoke("wall_seek", {
                      fraction: duration > 0 ? t / duration : 0,
                    })
                : undefined
            }
          />

          <span className="text-xs tabular-nums text-muted-foreground shrink-0">
            {formatTime(duration)}
          </span>
        </div>

        {!onWall && (
          <div className="flex items-center gap-1.5">
            <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-muted/60 text-xs font-semibold tabular-nums">
              <span
                className={
                  state.loop_a !== null
                    ? "text-emerald-400"
                    : "text-muted-foreground/40"
                }
                title={
                  state.loop_a !== null
                    ? `Loop start: ${formatTime(state.loop_a)}  (press A to update)`
                    : "Press A to set loop start"
                }
              >
                A
              </span>
              <span
                className={
                  state.loop_b !== null
                    ? "text-emerald-400"
                    : "text-muted-foreground/40"
                }
                title={
                  state.loop_b !== null
                    ? `Loop end: ${formatTime(state.loop_b)}  (press B to update)`
                    : "Press B to set loop end"
                }
              >
                B
              </span>
              {(state.loop_a !== null || state.loop_b !== null) && (
                <button
                  onClick={() => invoke("clear_loop").catch(() => {})}
                  className="opacity-60 hover:opacity-100 ml-0.5"
                  title="Clear loop (C)"
                >
                  <X size={12} />
                </button>
              )}
            </div>

            <button
              onClick={() => invoke("toggle_loop_file").catch(() => {})}
              className={
                "flex items-center justify-center w-8 h-7 rounded-md transition " +
                (state.loop_file
                  ? "bg-primary text-primary-foreground"
                  : "bg-muted/60 text-muted-foreground hover:bg-accent")
              }
              title={
                state.loop_file
                  ? "Loop whole video: on (L)"
                  : "Loop whole video: off (L)"
              }
            >
              <Repeat size={14} />
            </button>

            <label
              className="flex items-center gap-1.5 text-xs text-muted-foreground whitespace-nowrap cursor-pointer select-none"
              title="At the end of a video, play the next video in the same folder"
            >
              <input
                type="checkbox"
                checked={state.play_next}
                onChange={(e) => {
                  invoke("set_play_next", { enabled: e.target.checked }).catch(
                    () => {},
                  );
                  e.target.blur();
                }}
                className="accent-[var(--color-primary)] cursor-pointer"
              />
              Play Next
            </label>
          </div>
        )}

        <div className="speed-tools flex items-center gap-0.5 px-1.5 py-0.5 rounded-md bg-muted/60">
          {SPEEDS.map((s) => {
            const active = Math.abs((speed || 1) - s.value) < 0.001;
            return (
              <button
                key={s.value}
                onClick={() =>
                  invoke(onWall ? "wall_set_speed" : "set_speed", {
                    speed: s.value,
                  }).catch(() => {})
                }
                disabled={!loaded}
                className={
                  "px-2 py-0.5 rounded text-xs tabular-nums transition disabled:opacity-40 disabled:cursor-not-allowed " +
                  (active
                    ? "bg-primary text-primary-foreground"
                    : "hover:bg-accent text-muted-foreground")
                }
                title={`Playback speed ${s.label}`}
              >
                {s.label}
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1">
          <button
            onClick={() =>
              invoke(onWall ? "wall_reset_view" : "reset_view").catch(() => {})
            }
            disabled={!loaded}
            className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-muted hover:bg-accent text-xs tabular-nums disabled:opacity-40 disabled:cursor-not-allowed transition"
            title={
              onWall
                ? "Reset zoom & pan on all videos"
                : "Reset zoom & pan (or double-click the video)"
            }
          >
            <ZoomIn size={14} />
            {Math.round((zoom || 1) * 100)}%
          </button>

          <button
            onClick={() => invoke("toggle_fullscreen").catch(() => {})}
            className="flex items-center justify-center w-8 h-7 rounded-md bg-muted/60 text-muted-foreground hover:bg-accent transition"
            title={fullscreen ? "Exit full screen (F or Esc)" : "Full screen (F)"}
          >
            {fullscreen ? <Minimize size={14} /> : <Maximize size={14} />}
          </button>
          {startupUpdate && (
            <button
              onClick={() => setAboutOpen(true)}
              className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-primary text-primary-foreground text-xs font-medium hover:opacity-90 transition"
              title={`Version ${startupUpdate.latestVersion} is available`}
              aria-label="Update available"
            >
              <Download size={14} />
              <span className="update-label">Update</span>
            </button>
          )}
        </div>
      </div>

      <AboutDialog
        open={aboutOpen}
        version={appVersion}
        initialUpdateInfo={startupUpdate}
        onClose={() => setAboutOpen(false)}
      />
    </div>
  );
}
