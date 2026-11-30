import { useRef, useState } from "react";
import { GripVertical, Minus, Plus, Trash2, Volume2, X } from "lucide-react";

/** The most videos a wall holds (WALL_MAX in wall.rs). */
export const WALL_MAX = 16;

type Props = {
  paths: string[];
  /** Place in the list of the video that plays sound. */
  selected: number;
  rows: number;
  columns: number;
  fill: boolean;
  onAdd: () => void;
  onRemove: (index: number) => void;
  onMove: (from: number, to: number) => void;
  onSelect: (index: number) => void;
  onRows: (delta: number) => void;
  onFill: (fill: boolean) => void;
  /** Go back to the single player. The list stays. */
  onCloseWall: () => void;
  /** Take all videos off the wall. */
  onClear: () => void;
  /** Hide the panel. The wall stays. */
  onClose: () => void;
};

/** Pointer travel, in pixels, before a press on a row becomes a drag. */
const DRAG_START_PX = 4;

function fileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

type Drag = { from: number; to: number; startY: number; moved: boolean; rowHeight: number };

/**
 * The video wall's playlist. The wall shows the videos in list order. Drag
 * a row up or down to move its video; click a row to hear that video.
 */
export function WallPanel({
  paths,
  selected,
  rows,
  columns,
  fill,
  onAdd,
  onRemove,
  onMove,
  onSelect,
  onRows,
  onFill,
  onCloseWall,
  onClear,
  onClose,
}: Props) {
  const [drag, setDrag] = useState<Drag | null>(null);
  const dragRef = useRef<Drag | null>(null);

  /* While a row is dragged, show the list in the order it will have after the drop. */
  const order = paths.map((_, i) => i);
  if (drag && drag.moved && drag.from !== drag.to) {
    order.splice(drag.from, 1);
    order.splice(drag.to, 0, drag.from);
  }

  const update = (d: Drag | null) => {
    dragRef.current = d;
    setDrag(d);
  };

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>, index: number) => {
    if (e.button !== 0) return;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    /* The rows sit 2px apart (space-y-0.5). */
    update({ from: index, to: index, startY: e.clientY, moved: false, rowHeight: el.offsetHeight + 2 });
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const d = dragRef.current;
    if (!d) return;
    const dy = e.clientY - d.startY;
    const moved = d.moved || Math.abs(dy) > DRAG_START_PX;
    const to = Math.min(paths.length - 1, Math.max(0, d.from + Math.round(dy / d.rowHeight)));
    if (moved !== d.moved || to !== d.to) update({ ...d, moved, to });
  };

  const onPointerUp = () => {
    const d = dragRef.current;
    update(null);
    if (!d) return;
    if (!d.moved) onSelect(d.from);
    else if (d.to !== d.from) onMove(d.from, d.to);
  };

  return (
    <div className="w-72 shrink-0 flex flex-col border-l border-border bg-card text-sm">
      <div className="flex items-center gap-2 px-3 py-2 border-b border-border">
        <span className="font-semibold">Video wall</span>
        <span className="text-xs text-muted-foreground tabular-nums">
          {paths.length} of {WALL_MAX}
        </span>
        <button
          onClick={onClose}
          className="ml-auto flex items-center justify-center w-6 h-6 rounded hover:bg-accent text-muted-foreground transition"
          title="Hide this panel"
        >
          <X size={14} />
        </button>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-0.5 select-none">
        {paths.length === 0 && (
          <div className="px-2 py-6 text-center text-xs text-muted-foreground">
            No videos yet. Click Add to pick videos from any folder.
          </div>
        )}
        {order.map((index) => {
          const path = paths[index];
          const dragging = drag?.moved && drag.from === index;
          const isSelected = index === selected;
          return (
            <div
              key={`${index}-${path}`}
              onPointerDown={(e) => onPointerDown(e, index)}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={() => update(null)}
              className={
                "group flex items-center gap-1.5 h-8 pl-1 pr-1 rounded-md transition-colors " +
                (dragging
                  ? "bg-accent shadow-lg cursor-grabbing"
                  : isSelected
                    ? "bg-primary/15 cursor-grab"
                    : "hover:bg-muted cursor-grab")
              }
              title={`${path}\nClick to hear this video. Drag to move it.`}
            >
              <GripVertical size={14} className="shrink-0 text-muted-foreground/60" />
              <span className="w-5 shrink-0 text-right text-xs tabular-nums text-muted-foreground">
                {order.indexOf(index) + 1}
              </span>
              <span className="flex-1 min-w-0 truncate">{fileName(path)}</span>
              {isSelected && paths.length > 1 && (
                <Volume2 size={13} className="shrink-0 text-primary" />
              )}
              <button
                onPointerDown={(e) => e.stopPropagation()}
                onClick={() => onRemove(index)}
                className="shrink-0 flex items-center justify-center w-6 h-6 rounded text-muted-foreground opacity-60 group-hover:opacity-100 hover:bg-red-500/20 hover:text-red-400 transition"
                title="Take this video off the wall"
              >
                <Trash2 size={13} />
              </button>
            </div>
          );
        })}
      </div>

      <div className="p-2 border-t border-border">
        <button
          onClick={onAdd}
          disabled={paths.length >= WALL_MAX}
          className="w-full flex items-center justify-center gap-2 px-3 py-1.5 rounded-md bg-muted hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
          title={`Add videos (at most ${WALL_MAX}). Ctrl + click or Shift + click picks several.`}
        >
          <Plus size={14} />
          Add…
        </button>
      </div>

      <div className="px-3 py-2 border-t border-border space-y-2 text-xs">
        <div className="flex items-center gap-2">
          <span className="w-10 text-muted-foreground">Rows</span>
          <button
            onClick={() => onRows(-1)}
            disabled={rows <= 1}
            className="flex items-center justify-center w-6 h-6 rounded bg-muted/60 hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
            title="Fewer rows"
          >
            <Minus size={12} />
          </button>
          <span className="w-5 text-center tabular-nums font-semibold">{rows}</span>
          <button
            onClick={() => onRows(1)}
            disabled={rows >= paths.length}
            className="flex items-center justify-center w-6 h-6 rounded bg-muted/60 hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
            title="More rows"
          >
            <Plus size={12} />
          </button>
          {paths.length > 0 && (
            <span className="text-muted-foreground tabular-nums">
              {rows} × {columns}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <span className="w-10 text-muted-foreground">Size</span>
          <div className="flex items-center gap-0.5 px-1 py-0.5 rounded-md bg-muted/60">
            {[
              { value: false, label: "Fit", tip: "Show all of each video" },
              { value: true, label: "Fill", tip: "Fill each cell and cut off the sides" },
            ].map((o) => (
              <button
                key={o.label}
                onClick={() => onFill(o.value)}
                className={
                  "px-2 py-0.5 rounded transition " +
                  (fill === o.value
                    ? "bg-primary text-primary-foreground"
                    : "hover:bg-accent text-muted-foreground")
                }
                title={o.tip}
              >
                {o.label}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="p-2 border-t border-border flex gap-2">
        <button
          onClick={onClear}
          disabled={paths.length === 0}
          className="flex-1 px-3 py-1.5 rounded-md text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-40 disabled:cursor-not-allowed transition"
          title="Take all videos off the list"
        >
          Clear
        </button>
        <button
          onClick={onCloseWall}
          disabled={paths.length === 0}
          className="flex-1 px-3 py-1.5 rounded-md bg-muted hover:bg-accent disabled:opacity-40 disabled:cursor-not-allowed transition"
          title="Go back to the single player. The list stays; click Wall to show it again (Ctrl+W)"
        >
          Close wall
        </button>
      </div>
    </div>
  );
}
