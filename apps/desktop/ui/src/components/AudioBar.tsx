import { Pause, Play, SkipBack, SkipForward, X } from "lucide-solid";
import { Show } from "solid-js";
import { formatDuration } from "../format";
import { t } from "../i18n";
import { player } from "../media/player";
import { Scrubber } from "./Scrubber";

/** Bar above the timeline with the track that is playing, like in Telegram. */
export function AudioBar() {
  const p = player;
  const frac = () => (p.duration() > 0 ? Math.min(1, p.position() / p.duration()) : 0);
  return (
    <Show when={p.current()}>
      {(track) => (
        <div class="audio-bar" role="region" aria-label={t("media.nowPlaying")}>
          <button type="button" class="icon-btn" aria-label={t("media.prev")} disabled={!p.hasPrev() && p.position() < 1} onClick={() => p.prev()}>
            <SkipBack size={16} />
          </button>
          <button type="button" class="icon-btn" aria-label={p.playing() ? t("media.pause") : t("media.play")} onClick={() => p.pauseToggle()}>
            <Show when={p.playing()} fallback={<Play size={18} />}><Pause size={18} /></Show>
          </button>
          <button type="button" class="icon-btn" aria-label={t("media.next")} disabled={!p.hasNext()} onClick={() => p.next()}>
            <SkipForward size={16} />
          </button>
          <div class="audio-bar-main">
            <div class="audio-bar-title ellipsis">
              <b>{track().kind === "voice" ? t("chat.voice") : track().title}</b>
              <span class="muted small"> · {track().sender}</span>
            </div>
            <div class="audio-bar-seek">
              <Scrubber value={frac()} onSeek={(f) => p.seek(f * p.duration())} />
              <span class="muted small tabular">{formatDuration(p.position() * 1000)} / {formatDuration(p.duration() * 1000)}</span>
            </div>
          </div>
          <button type="button" class="rate-btn" aria-label={t("media.speed", { rate: `${p.rate()}×` })} onClick={() => p.cycleRate()}>
            {p.rate()}×
          </button>
          <button type="button" class="icon-btn" aria-label={t("media.close")} onClick={() => p.stop()}>
            <X size={16} />
          </button>
        </div>
      )}
    </Show>
  );
}
