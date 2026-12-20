import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Volume1, Volume2, VolumeX } from "lucide-react";

export function VolumeControl() {
  const [volume, setVolume] = useState(100);
  const lastAudible = useRef(100);
  const confirmed = useRef(100);
  const edited = useRef(false);
  const pending = useRef<number | null>(null);
  const sending = useRef(false);

  useEffect(() => {
    let active = true;
    invoke<number>("get_volume").then((value) => {
      if (!active || edited.current) return;
      const level = Math.round(Math.min(100, Math.max(0, value)));
      confirmed.current = level;
      if (level > 0) lastAudible.current = level;
      setVolume(level);
    }).catch(console.error);
    return () => { active = false; };
  }, []);

  const changeVolume = async (level: number) => {
    edited.current = true;
    setVolume(level);
    if (level > 0) lastAudible.current = level;
    pending.current = level;
    if (sending.current) return;
    sending.current = true;
    while (pending.current !== null) {
      const next = pending.current;
      pending.current = null;
      try {
        await invoke("set_volume", { volume: next });
        confirmed.current = next;
      } catch (error) {
        console.error("Volume change failed", error);
        if (pending.current === null) setVolume(confirmed.current);
      }
    }
    sending.current = false;
  };

  const muted = volume === 0;
  const Icon = muted ? VolumeX : volume < 50 ? Volume1 : Volume2;
  return (
    <div className="volume-control flex items-center gap-1.5 rounded-md bg-muted pr-2 text-primary">
      <button
        type="button"
        aria-label={muted ? "Unmute" : "Mute"}
        title={muted ? `Restore volume to ${lastAudible.current}%` : "Mute"}
        onClick={() => changeVolume(muted ? lastAudible.current : 0)}
        onKeyDown={(event) => { if (event.code === "Space") event.stopPropagation(); }}
        className="grid size-8 place-items-center rounded-md hover:bg-accent focus-visible:outline-primary"
      >
        <Icon size={16} />
      </button>
      <input
        type="range"
        min={0}
        max={100}
        value={volume}
        aria-label="Volume"
        aria-valuetext={`${volume}%`}
        onChange={(event) => changeVolume(event.currentTarget.valueAsNumber)}
        onKeyDown={(event) => {
          if (["ArrowLeft", "ArrowRight", "PageDown", "PageUp"].includes(event.key)) {
            event.stopPropagation();
          }
        }}
        className="h-7 w-16 cursor-pointer accent-primary focus-visible:outline-primary"
      />
      <span aria-hidden="true" className="w-[4ch] text-right text-xs tabular-nums text-foreground">
        {volume}%
      </span>
    </div>
  );
}
