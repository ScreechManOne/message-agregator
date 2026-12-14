import { Film, Music, Pause, Play } from "lucide-solid";
import { createEffect, createMemo, createResource, createSignal, For, onCleanup, Show } from "solid-js";
import type { Attachment, MediaId, Message } from "../bindings/types";
import { formatDuration } from "../format";
import { t } from "../i18n";
import { player, tracksOf } from "../media/player";
import { mediaSrc, original, thumb, trackTitle } from "../media/source";
import { createOnScreen, createVisible } from "../media/visible";
import { viewer, viewerItems } from "../media/viewer";
import { useStore } from "../store";
import { Scrubber } from "./Scrubber";

/** Longest side of a picture in the chat, in CSS pixels. */
const MAX_W = 320;
const MAX_H = 360;
const ROUND_SIZE = 240;

function boxStyle(a: Attachment) {
  const w = a.width ?? 4;
  const h = a.height ?? 3;
  return { width: `${Math.min(MAX_W, a.width ?? MAX_W)}px`, "aspect-ratio": `${w} / ${h}`, "max-height": `${MAX_H}px` };
}

/** URL of a thumbnail, fetched when the element comes near the screen. */
function createThumb(
  id: () => MediaId | null,
  mime: () => string,
  w = 2 * MAX_W,
  h = 2 * MAX_H,
  seen?: () => boolean,
) {
  const s = useStore();
  const [ownVisible, ref] = createVisible();
  const visible = seen ?? ownVisible;
  const [src] = createResource(
    () => (visible() ? id() : null),
    (media) => mediaSrc(s.core, media, thumb(w, h), mime()).catch(() => ""),
  );
  return { src: () => src() || undefined, ref };
}

/** The list is built at click time, so it includes messages that arrived after render. */
function openViewer(s: ReturnType<typeof useStore>, messageId: string) {
  viewer.open(viewerItems(s.messages()), messageId);
}

function Caption(props: { text?: string | null }) {
  return <Show when={props.text}>{(c) => <p class="msg-text media-caption">{c()}</p>}</Show>;
}

export function ImageBody(props: { message: Message; attachment: Attachment; caption?: string | null }) {
  const s = useStore();
  // Animated formats must not be flattened by a thumbnail.
  const animated = () => /^image\/(gif|webp|apng)/.test(props.attachment.mime);
  const sticker = () => props.attachment.mime === "image/webp" && (props.attachment.width ?? 999) <= 512;
  const { src, ref } = createThumb(() => props.attachment.id, () => props.attachment.mime);
  const [full] = createResource(
    () => (animated() ? props.attachment.id : null),
    (id) => mediaSrc(s.core, id, original, props.attachment.mime).catch(() => ""),
  );
  const shown = () => (animated() ? full() || src() : src());
  return (
    <div class="media-wrap">
      <button
        type="button"
        class="media-box"
        classList={{ sticker: sticker() }}
        ref={ref}
        style={boxStyle(props.attachment)}
        aria-label={t("media.open", { name: props.attachment.name })}
        onClick={() => openViewer(s, props.message.id)}
      >
        <Show when={shown()} fallback={<span class="media-skeleton" />}>
          {(url) => <img src={url()} alt={props.attachment.name} loading="lazy" draggable={false} />}
        </Show>
      </button>
      <Caption text={props.caption} />
    </div>
  );
}

export function VideoBody(props: {
  message: Message;
  attachment: Attachment;
  caption?: string | null;
  thumbnail?: MediaId | null;
}) {
  const s = useStore();
  const { src, ref } = createThumb(() => props.thumbnail ?? null, () => "image/jpeg");
  return (
    <div class="media-wrap">
      <button
        type="button"
        class="media-box"
        ref={ref}
        style={boxStyle(props.attachment)}
        aria-label={t("media.open", { name: props.attachment.name })}
        onClick={() => openViewer(s, props.message.id)}
      >
        <Show when={src()} fallback={<span class="media-skeleton"><Film size={28} /></span>}>
          {(url) => <img src={url()} alt="" loading="lazy" draggable={false} />}
        </Show>
        <span class="play-disc"><Play size={22} /></span>
        <Show when={props.attachment.duration_ms}>
          {(d) => <span class="media-chip">{formatDuration(d())}</span>}
        </Show>
      </button>
      <Caption text={props.caption} />
    </div>
  );
}

/** Clip that loops silently while it is on screen. */
export function GifBody(props: { message: Message; attachment: Attachment; caption?: string | null; thumbnail?: MediaId | null }) {
  const s = useStore();
  const [visible, ref] = createVisible();
  const [onScreen, watch] = createOnScreen();
  const { src: poster } = createThumb(() => props.thumbnail ?? null, () => "image/jpeg", 2 * MAX_W, 2 * MAX_H, visible);
  const [src] = createResource(
    () => (visible() ? props.attachment.id : null),
    (id) => mediaSrc(s.core, id, original, props.attachment.mime).catch(() => ""),
  );
  let video: HTMLVideoElement | undefined;
  createEffect(() => {
    if (!video) return;
    if (onScreen()) void video.play().catch(() => undefined);
    else video.pause();
  });
  return (
    <div class="media-wrap">
      <button
        type="button"
        class="media-box"
        ref={(el) => { ref(el); watch(el); }}
        style={boxStyle(props.attachment)}
        aria-label={t("media.open", { name: props.attachment.name })}
        onClick={() => openViewer(s, props.message.id)}
      >
        <Show when={src()} fallback={<span class="media-skeleton" />}>
          {(url) => (
            <video ref={video} src={url()} poster={poster()} muted loop autoplay playsinline preload="auto" />
          )}
        </Show>
        <span class="media-chip">{t("media.gif")}</span>
      </button>
      <Caption text={props.caption} />
    </div>
  );
}

let activeRound: { stop: () => void } | undefined;

/** Round video message: a muted loop in a circle; a click plays it with sound and a progress ring. */
export function RoundBody(props: { message: Message; attachment: Attachment; thumbnail?: MediaId | null }) {
  const s = useStore();
  const [visible, ref] = createVisible();
  const [onScreen, watch] = createOnScreen();
  const { src: poster } = createThumb(() => props.thumbnail ?? null, () => "image/jpeg", 2 * ROUND_SIZE, 2 * ROUND_SIZE, visible);
  const [src] = createResource(
    () => (visible() ? props.attachment.id : null),
    (id) => mediaSrc(s.core, id, original, props.attachment.mime).catch(() => ""),
  );
  const [sound, setSound] = createSignal(false);
  const [paused, setPaused] = createSignal(false);
  const [progress, setProgress] = createSignal(0);
  let video: HTMLVideoElement | undefined;

  const R = ROUND_SIZE / 2 - 3;
  const C = 2 * Math.PI * R;

  function backToLoop() {
    setSound(false);
    setPaused(false);
    setProgress(0);
    if (!video) return;
    video.muted = true;
    video.loop = true;
    void video.play().catch(() => undefined);
  }
  const handle = { stop: backToLoop };

  function click() {
    if (!video) return;
    if (!sound()) {
      activeRound?.stop();
      activeRound = handle;
      if (player.playing()) player.pauseToggle();
      video.muted = false;
      video.loop = false;
      video.currentTime = 0;
      setSound(true);
      setPaused(false);
      void video.play().catch(() => undefined);
    } else if (video.paused) {
      void video.play();
      setPaused(false);
    } else {
      video.pause();
      setPaused(true);
    }
  }
  createEffect(() => {
    if (!video || sound()) return;
    if (onScreen()) void video.play().catch(() => undefined);
    else video.pause();
  });
  onCleanup(() => {
    if (activeRound === handle) activeRound = undefined;
  });
  const total = () =>
    video && Number.isFinite(video.duration) && video.duration > 0 ? video.duration : (props.attachment.duration_ms ?? 0) / 1000;

  return (
    <div class="round-wrap">
      <button
        type="button"
        class="round-box"
        ref={(el) => { ref(el); watch(el); }}
        style={{ width: `${ROUND_SIZE}px`, height: `${ROUND_SIZE}px` }}
        aria-label={t("media.round")}
        aria-pressed={sound()}
        onClick={click}
      >
        <Show when={src()} fallback={<Show when={poster()}>{(p) => <img src={p()} alt="" />}</Show>}>
          {(url) => (
            <video
              ref={video}
              src={url()}
              poster={poster()}
              muted
              loop
              autoplay
              playsinline
              preload="auto"
              onTimeUpdate={() => sound() && total() > 0 && setProgress((video?.currentTime ?? 0) / total())}
              onEnded={backToLoop}
            />
          )}
        </Show>
        <svg class="round-ring" viewBox={`0 0 ${ROUND_SIZE} ${ROUND_SIZE}`} aria-hidden="true">
          <Show when={sound()}>
            <circle cx={ROUND_SIZE / 2} cy={ROUND_SIZE / 2} r={R} stroke-dasharray={String(C)} stroke-dashoffset={String(C * (1 - progress()))} />
          </Show>
        </svg>
        <Show when={!sound() || paused()}>
          <span class="play-disc"><Play size={22} /></span>
        </Show>
      </button>
      <span class="muted small tabular">{formatDuration(((sound() ? video?.currentTime : undefined) ?? 0) * 1000 || (props.attachment.duration_ms ?? 0))}</span>
    </div>
  );
}

function PlayButton(props: { track: ReturnType<typeof tracksOf>[number]; playlist: () => ReturnType<typeof tracksOf> }) {
  const s = useStore();
  const here = () => player.current()?.id === props.track.id;
  const active = () => here() && player.playing();
  return (
    <button
      type="button"
      class="play-btn"
      aria-label={active() ? t("media.pause") : t("media.play")}
      onClick={() => player.toggle(s.core, props.track, props.playlist())}
    >
      <Show when={active()} fallback={<Play size={18} />}><Pause size={18} /></Show>
    </button>
  );
}

function useTrack(message: () => Message) {
  const s = useStore();
  const playlist = createMemo(() => tracksOf(s.messages()));
  const track = createMemo(() => playlist().find((x) => x.id === message().id) ?? tracksOf([message()])[0]!);
  const here = () => player.current()?.id === message().id;
  const total = () => (here() && player.duration() > 0 ? player.duration() : (track().durationMs ?? 0) / 1000);
  const frac = () => (here() && total() > 0 ? Math.min(1, player.position() / total()) : 0);
  const seek = (f: number) => {
    if (here()) player.seek(f * total());
    else player.toggle(s.core, track(), playlist());
  };
  return { playlist, track, here, total, frac, seek };
}

/** Deterministic bars for voice messages that came without a waveform. */
export function placeholderWaveform(seed: string, n = 40): number[] {
  let h = 2166136261;
  for (const c of seed) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return Array.from({ length: n }, () => {
    h = Math.imul(h ^ (h >>> 15), 2246822507) >>> 0;
    return 40 + (h % 180);
  });
}

export function VoiceBody(props: { message: Message; attachment: Attachment; waveform: number[] }) {
  const tr = useTrack(() => props.message);
  const bars = createMemo(() => (props.waveform.length > 0 ? props.waveform : placeholderWaveform(props.attachment.id)));
  return (
    <div class="audio-card voice">
      <PlayButton track={tr.track()} playlist={tr.playlist} />
      <div class="voice-main">
        <div
          class="waveform"
          role="slider"
          tabIndex={0}
          aria-label={t("media.seek")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(tr.frac() * 100)}
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            tr.seek(Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)));
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowRight") tr.seek(Math.min(1, tr.frac() + 0.05));
            if (e.key === "ArrowLeft") tr.seek(Math.max(0, tr.frac() - 0.05));
          }}
        >
          <For each={bars()}>
            {(v, i) => <i classList={{ played: i() / bars().length < tr.frac() }} style={{ height: `${Math.max(12, (v / 255) * 100)}%` }} />}
          </For>
        </div>
        <span class="muted small tabular">
          {formatDuration((tr.here() ? player.position() : tr.total()) * 1000)}
        </span>
      </div>
      <Show when={tr.here()}>
        <button type="button" class="rate-btn" aria-label={t("media.speed", { rate: `${player.rate()}×` })} onClick={() => player.cycleRate()}>
          {player.rate()}×
        </button>
      </Show>
    </div>
  );
}

export function AudioBody(props: { message: Message; attachment: Attachment; caption?: string | null }) {
  const tr = useTrack(() => props.message);
  return (
    <div class="media-wrap">
      <div class="audio-card music">
        <PlayButton track={tr.track()} playlist={tr.playlist} />
        <div class="music-main">
          <div class="music-title ellipsis"><Music size={14} /> {trackTitle(props.attachment.name)}</div>
          <div class="music-seek">
            <Scrubber value={tr.frac()} onSeek={tr.seek} />
            <span class="muted small tabular">
              {formatDuration((tr.here() ? player.position() : 0) * 1000)} / {formatDuration(tr.total() * 1000)}
            </span>
          </div>
        </div>
      </div>
      <Caption text={props.caption} />
    </div>
  );
}

