import { ChevronLeft, ChevronRight, Download, Maximize, Pause, Play, Volume2, VolumeX, X, ZoomIn, ZoomOut } from "lucide-solid";
import { createEffect, createMemo, createResource, createSignal, on, onCleanup, onMount, Show, untrack } from "solid-js";
import { Portal } from "solid-js/web";
import { formatClock, formatDuration, dayLabel } from "../format";
import { t } from "../i18n";
import { player } from "../media/player";
import { mediaSrc, original, thumb } from "../media/source";
import { viewer, type ViewerItem } from "../media/viewer";
import { useStore } from "../store";
import { Scrubber } from "./Scrubber";

const MIN_SCALE = 1;
const MAX_SCALE = 8;
const SWIPE_PX = 80;
const SPEEDS = [1, 1.5, 2, 0.5] as const;

/** Full-screen viewer of the pictures, videos and GIFs of a chat, like the one in Telegram. */
export function MediaViewer() {
  return (
    <Show when={viewer.index() !== null}>
      <Portal>
        <ViewerBody />
      </Portal>
    </Show>
  );
}

function ViewerBody() {
  const s = useStore();
  let root: HTMLDivElement | undefined;
  const item = createMemo<ViewerItem | undefined>(() => viewer.items()[viewer.index() ?? -1]);
  const [scale, setScale] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 0, y: 0 });
  const previous = document.activeElement as HTMLElement | null;

  const [full] = createResource(item, (it) => mediaSrc(s.core, it.attachment.id, original, it.attachment.mime).catch(() => ""));
  const [preview] = createResource(item, (it) =>
    it.kind === "image"
      ? mediaSrc(s.core, it.attachment.id, thumb(1280, 1280), it.attachment.mime).catch(() => "")
      : it.thumbnail
        ? mediaSrc(s.core, it.thumbnail.id, thumb(1280, 1280), it.thumbnail.mime).catch(() => "")
        : "",
  );

  // Neighbours load in the background, so a swipe shows the picture at once.
  createEffect(
    on(
      () => viewer.index(),
      (i) => {
        if (i === null) return;
        for (const n of [viewer.items()[i + 1], viewer.items()[i - 1]]) {
          if (n && n.kind === "image") void mediaSrc(s.core, n.attachment.id, original, n.attachment.mime).catch(() => undefined);
        }
        setScale(1);
        setPan({ x: 0, y: 0 });
      },
    ),
  );

  const zoom = (factor: number) => {
    const next = Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale() * factor));
    setScale(next);
    if (next === 1) setPan({ x: 0, y: 0 });
  };

  function onKey(e: KeyboardEvent) {
    if ((e.target as HTMLElement | null)?.getAttribute?.("role") === "slider") return;
    switch (e.key) {
      case "Escape": viewer.close(); break;
      case "ArrowRight": viewer.go(1); break;
      case "ArrowLeft": viewer.go(-1); break;
      case "+": case "=": zoom(1.5); break;
      case "-": zoom(1 / 1.5); break;
      case "0": setScale(1); setPan({ x: 0, y: 0 }); break;
      default: return;
    }
    e.preventDefault();
  }
  onMount(() => {
    root?.focus();
    window.addEventListener("keydown", onKey);
    if (player.playing()) player.pauseToggle();
  });
  onCleanup(() => {
    window.removeEventListener("keydown", onKey);
    previous?.focus?.();
  });

  async function save() {
    const it = item();
    if (!it) return;
    try {
      if (s.core.saveMedia) {
        const path = await s.core.saveMedia(it.attachment.id, it.attachment.mime, it.attachment.name);
        s.flash("ok", t("media.saved", { path }));
      } else {
        const url = full();
        if (!url) return;
        const a = document.createElement("a");
        a.href = url;
        a.download = it.attachment.name;
        a.click();
      }
    } catch {
      s.flash("error", t("media.saveFailed"));
    }
  }

  // Dragging: pan a zoomed picture, or swipe sideways at 1x to go to the neighbour.
  let drag: { x: number; y: number; px: number; py: number } | undefined;
  const onPointerDown = (e: PointerEvent) => {
    if ((e.target as HTMLElement).closest(".viewer-controls, .viewer-top, .viewer-nav")) return;
    drag = { x: e.clientX, y: e.clientY, px: pan().x, py: pan().y };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: PointerEvent) => {
    if (!drag || scale() === 1) return;
    setPan({ x: drag.px + e.clientX - drag.x, y: drag.py + e.clientY - drag.y });
  };
  const onPointerUp = (e: PointerEvent) => {
    if (drag && scale() === 1) {
      const dx = e.clientX - drag.x;
      if (Math.abs(dx) > SWIPE_PX && Math.abs(dx) > Math.abs(e.clientY - drag.y)) viewer.go(dx < 0 ? 1 : -1);
    }
    drag = undefined;
  };

  return (
    <div
      ref={root}
      class="viewer"
      role="dialog"
      aria-modal="true"
      aria-label={t("media.viewer")}
      tabIndex={-1}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onWheel={(e) => {
        if (item()?.kind !== "image") return;
        e.preventDefault();
        zoom(e.deltaY < 0 ? 1.2 : 1 / 1.2);
      }}
    >
      <Show when={item()}>
        {(it) => (
          <>
            <header class="viewer-top">
              <div class="viewer-who">
                <b>{it().message.sender.display_name}</b>
                <span class="small">{dayLabel(it().message.timestamp)}, {formatClock(it().message.timestamp)}</span>
              </div>
              <span class="viewer-count small tabular">{t("media.counter", { n: (viewer.index() ?? 0) + 1, total: viewer.items().length })}</span>
              <Show when={it().kind === "image"}>
                <button type="button" class="icon-btn" aria-label={t("media.zoomOut")} onClick={() => zoom(1 / 1.5)}><ZoomOut size={18} /></button>
                <button type="button" class="icon-btn" aria-label={t("media.zoomIn")} onClick={() => zoom(1.5)}><ZoomIn size={18} /></button>
              </Show>
              <button type="button" class="icon-btn" aria-label={t("media.save")} title={t("media.save")} onClick={() => void save()}><Download size={18} /></button>
              <button type="button" class="icon-btn" aria-label={t("media.close")} title={t("media.close")} onClick={() => viewer.close()}><X size={18} /></button>
            </header>

            <div class="viewer-stage" onDblClick={() => it().kind === "image" && (scale() > 1 ? zoom(1 / scale()) : setScale(2.5))}>
              <Show
                when={it().kind === "image"}
                fallback={<ViewerVideo item={it()} src={full()} poster={preview() || undefined} />}
              >
                <img
                  class="viewer-img"
                  src={full() || preview() || undefined}
                  alt={it().attachment.name}
                  draggable={false}
                  style={{ transform: `translate(${pan().x}px, ${pan().y}px) scale(${scale()})`, cursor: scale() > 1 ? "grab" : "default" }}
                />
              </Show>
            </div>

            <Show when={it().caption}>{(c) => <p class="viewer-caption">{c()}</p>}</Show>

            <Show when={viewer.index()! > 0}>
              <button type="button" class="viewer-nav prev" aria-label={t("media.prev")} onClick={() => viewer.go(-1)}><ChevronLeft size={28} /></button>
            </Show>
            <Show when={viewer.index()! < viewer.items().length - 1}>
              <button type="button" class="viewer-nav next" aria-label={t("media.next")} onClick={() => viewer.go(1)}><ChevronRight size={28} /></button>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}

function ViewerVideo(props: { item: ViewerItem; src?: string; poster?: string }) {
  let video: HTMLVideoElement | undefined;
  const [playing, setPlaying] = createSignal(false);
  const [time, setTime] = createSignal(0);
  const [muted, setMuted] = createSignal(untrack(() => props.item.kind === "gif"));
  const [speed, setSpeed] = createSignal<number>(1);
  const [failed, setFailed] = createSignal(false);
  const declared = () => (props.item.attachment.duration_ms ?? 0) / 1000;
  const dur = () => (video && Number.isFinite(video.duration) && video.duration > 0 ? video.duration : declared());
  const isGif = () => props.item.kind === "gif";
  const toggle = () => (video?.paused ? void video.play() : video?.pause());

  return (
    <div class="viewer-video">
      <Show
        when={!failed()}
        fallback={<p class="viewer-error">{t("media.loadFailed")}</p>}
      >
        <video
          ref={video}
          src={props.src}
          poster={props.poster}
          autoplay
          loop={isGif()}
          muted={muted()}
          playsinline
          onClick={toggle}
          onPlay={() => setPlaying(true)}
          onPause={() => setPlaying(false)}
          onTimeUpdate={() => setTime(video?.currentTime ?? 0)}
          onError={() => props.src && setFailed(true)}
        />
      </Show>
      <Show when={!isGif()}>
        <div class="viewer-controls">
          <button type="button" class="icon-btn" aria-label={playing() ? t("media.pause") : t("media.play")} onClick={toggle}>
            <Show when={playing()} fallback={<Play size={18} />}><Pause size={18} /></Show>
          </button>
          <span class="small tabular">{formatDuration(time() * 1000)}</span>
          <Scrubber value={dur() > 0 ? Math.min(1, time() / dur()) : 0} onSeek={(f) => video && (video.currentTime = f * dur())} />
          <span class="small tabular">{formatDuration(dur() * 1000)}</span>
          <button
            type="button"
            class="rate-btn"
            aria-label={t("media.speed", { rate: `${speed()}×` })}
            onClick={() => {
              const n = SPEEDS[(SPEEDS.indexOf(speed() as (typeof SPEEDS)[number]) + 1) % SPEEDS.length] ?? 1;
              setSpeed(n);
              if (video) video.playbackRate = n;
            }}
          >
            {speed()}×
          </button>
          <button type="button" class="icon-btn" aria-label={muted() ? t("media.unmute") : t("media.mute")} onClick={() => setMuted(!muted())}>
            <Show when={muted()} fallback={<Volume2 size={18} />}><VolumeX size={18} /></Show>
          </button>
          <button type="button" class="icon-btn" aria-label={t("media.fullscreen")} onClick={() => void video?.requestFullscreen?.()}><Maximize size={18} /></button>
        </div>
      </Show>
    </div>
  );
}
