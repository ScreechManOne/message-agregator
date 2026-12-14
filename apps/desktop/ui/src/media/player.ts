// One audio player for the whole app: voice messages and music in a chat share a queue, play
// one after another and are controlled from the bar above the timeline.
import { createRoot, createSignal } from "solid-js";
import type { MediaId, Message } from "../bindings/types";
import type { CoreClient } from "../core/client";
import { mediaSrc, original, trackTitle } from "./source";

export interface Track {
  /** Message id, unique in a chat. */
  id: string;
  media: MediaId;
  mime: string;
  kind: "voice" | "music";
  title: string;
  sender: string;
  durationMs: number | null;
}

/** Audio messages of a conversation in order. */
export function tracksOf(messages: Message[]): Track[] {
  const out: Track[] = [];
  for (const m of messages) {
    const b = m.body;
    if (b.type !== "voice" && b.type !== "audio") continue;
    out.push({
      id: m.id,
      media: b.attachment.id,
      mime: b.attachment.mime,
      kind: b.type === "voice" ? "voice" : "music",
      title: b.type === "voice" ? "" : trackTitle(b.attachment.name),
      sender: m.sender.display_name,
      durationMs: b.attachment.duration_ms ?? null,
    });
  }
  return out;
}

export const RATES = [1, 1.5, 2] as const;

function create() {
  const [current, setCurrent] = createSignal<Track | null>(null);
  const [queue, setQueue] = createSignal<Track[]>([]);
  const [playing, setPlaying] = createSignal(false);
  const [position, setPosition] = createSignal(0); // seconds
  const [duration, setDuration] = createSignal(0); // seconds
  const [rate, setRateSignal] = createSignal<number>(1);
  const [error, setError] = createSignal(false);
  let audio: HTMLAudioElement | undefined;
  let core: CoreClient | undefined;
  // Bumped on every play(), so a slow download of a skipped track cannot start late.
  let ticket = 0;

  function el(): HTMLAudioElement {
    if (audio) return audio;
    audio = new Audio();
    audio.preload = "auto";
    audio.addEventListener("timeupdate", () => setPosition(audio?.currentTime ?? 0));
    audio.addEventListener("durationchange", () => {
      if (audio && Number.isFinite(audio.duration)) setDuration(audio.duration);
    });
    audio.addEventListener("play", () => setPlaying(true));
    audio.addEventListener("pause", () => setPlaying(false));
    audio.addEventListener("ended", () => {
      setPlaying(false);
      next(true);
    });
    audio.addEventListener("error", () => {
      setError(true);
      setPlaying(false);
    });
    return audio;
  }

  async function play(c: CoreClient, track: Track, tracks: Track[]) {
    core = c;
    const mine = ++ticket;
    const a = el();
    a.pause();
    setQueue(tracks);
    setCurrent(track);
    setError(false);
    setPosition(0);
    setDuration((track.durationMs ?? 0) / 1000);
    try {
      const src = await mediaSrc(c, track.media, original, track.mime);
      if (mine !== ticket) return;
      a.src = src;
      a.playbackRate = rate();
      await a.play();
    } catch {
      if (mine === ticket) setError(true);
    }
  }

  /** Play or pause the given track; starts it (with its queue) when it is not the current one. */
  function toggle(c: CoreClient, track: Track, tracks: Track[]) {
    if (current()?.id === track.id && audio?.src) {
      if (audio.paused) void audio.play();
      else audio.pause();
      return;
    }
    void play(c, track, tracks);
  }

  /** Pauses or resumes the current track. */
  function pauseToggle() {
    if (!audio?.src) return;
    if (audio.paused) void audio.play();
    else audio.pause();
  }

  function step(delta: number): Track | undefined {
    const q = queue();
    const i = q.findIndex((x) => x.id === current()?.id);
    return i < 0 ? undefined : q[i + delta];
  }

  /** `auto` is the end of a track: only a track of the same kind follows (voice after voice). */
  function next(auto = false) {
    const n = step(1);
    if (n && core && (!auto || n.kind === current()?.kind)) void play(core, n, queue());
    else if (auto) setPlaying(false);
  }

  function prev() {
    // Past the first seconds, "previous" restarts the current track, like in any player.
    if ((audio?.currentTime ?? 0) > 3 || !step(-1)) {
      seek(0);
      return;
    }
    const p = step(-1);
    if (p && core) void play(core, p, queue());
  }

  function seek(seconds: number) {
    if (!audio) return;
    audio.currentTime = Math.max(0, seconds);
    setPosition(audio.currentTime);
  }

  function setRate(r: number) {
    setRateSignal(r);
    if (audio) audio.playbackRate = r;
  }

  function cycleRate() {
    const i = RATES.findIndex((r) => r === rate());
    setRate(RATES[(i + 1) % RATES.length] ?? 1);
  }

  function stop() {
    ticket++;
    audio?.pause();
    if (audio) audio.removeAttribute("src");
    setCurrent(null);
    setPlaying(false);
    setPosition(0);
  }

  return {
    current, queue, playing, position, duration, rate, error,
    toggle, pauseToggle, next: () => next(false), prev, seek, setRate, cycleRate, stop,
    hasNext: () => step(1) !== undefined,
    hasPrev: () => step(-1) !== undefined,
  };
}

/** The app-wide player. */
export const player = createRoot(create);
