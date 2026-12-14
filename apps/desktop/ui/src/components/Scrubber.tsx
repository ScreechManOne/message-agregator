import { createSignal } from "solid-js";
import { t } from "../i18n";

/** Horizontal seek bar. `value` is 0..1; `onSeek` gets 0..1. Works with mouse, touch and keys. */
export function Scrubber(props: { value: number; onSeek: (fraction: number) => void; label?: string; class?: string }) {
  let track: HTMLDivElement | undefined;
  const [dragging, setDragging] = createSignal(false);
  const fraction = (e: PointerEvent) => {
    const r = track?.getBoundingClientRect();
    if (!r || r.width === 0) return 0;
    return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
  };
  return (
    <div
      ref={track}
      class={`scrubber ${props.class ?? ""}`}
      classList={{ dragging: dragging() }}
      role="slider"
      tabIndex={0}
      aria-label={props.label ?? t("media.seek")}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(props.value * 100)}
      onPointerDown={(e) => {
        e.stopPropagation();
        track?.setPointerCapture(e.pointerId);
        setDragging(true);
        props.onSeek(fraction(e));
      }}
      onPointerMove={(e) => dragging() && props.onSeek(fraction(e))}
      onPointerUp={() => setDragging(false)}
      onPointerCancel={() => setDragging(false)}
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        const step = e.key === "ArrowRight" ? 0.05 : e.key === "ArrowLeft" ? -0.05 : 0;
        if (step === 0) return;
        e.preventDefault();
        e.stopPropagation();
        props.onSeek(Math.min(1, Math.max(0, props.value + step)));
      }}
    >
      <div class="scrubber-fill" style={{ width: `${props.value * 100}%` }} />
    </div>
  );
}
