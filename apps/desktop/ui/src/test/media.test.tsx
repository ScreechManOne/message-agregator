import { fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import type { Message } from "../bindings/types";
import { placeholderWaveform } from "../components/MediaBody";
import { createMockCore } from "../core/mock";
import { formatDuration } from "../format";
import { player, tracksOf } from "../media/player";
import { trackTitle } from "../media/source";
import { viewer, viewerItems } from "../media/viewer";

const att = (id: string, name: string, mime = "image/jpeg") => ({
  id, name, mime, size_bytes: 1, width: null, height: null, duration_ms: 1000,
});
const sender = { display_name: "Даша", external_id: "d", is_self: false };
const msg = (id: string, body: Message["body"]): Message => ({
  id, conversation: "c", sender, timestamp: 0, body, reply_to: null, reactions: [], edited: false, status: "delivered",
});

describe("media helpers", () => {
  it("formats durations", () => {
    expect(formatDuration(0)).toBe("0:00");
    expect(formatDuration(42_000)).toBe("0:42");
    expect(formatDuration(725_000)).toBe("12:05");
    expect(formatDuration(3_750_000)).toBe("1:02:30");
  });

  it("cleans track titles", () => {
    expect(trackTitle("Утренний_плейлист.mp3")).toBe("Утренний плейлист");
    expect(trackTitle("noext")).toBe("noext");
  });

  it("placeholder waveform is stable and bounded", () => {
    const a = placeholderWaveform("mxc://x/1");
    expect(a).toEqual(placeholderWaveform("mxc://x/1"));
    expect(a).not.toEqual(placeholderWaveform("mxc://x/2"));
    expect(a.every((v) => v >= 40 && v < 220)).toBe(true);
  });

  it("the viewer lists pictures, videos and GIFs but not round videos", () => {
    const list: Message[] = [
      msg("1", { type: "text", text: "hi" }),
      msg("2", { type: "image", attachment: att("a", "a.jpg"), caption: "x" }),
      msg("3", { type: "video", attachment: att("b", "b.mp4", "video/mp4"), caption: null, kind: "round", thumbnail: null }),
      msg("4", { type: "video", attachment: att("c", "c.mp4", "video/mp4"), caption: null, kind: "gif", thumbnail: "t" }),
      msg("5", { type: "video", attachment: att("d", "d.mp4", "video/mp4"), caption: null, kind: "video", thumbnail: null }),
    ];
    const items = viewerItems(list);
    expect(items.map((i) => [i.message.id, i.kind])).toEqual([["2", "image"], ["4", "gif"], ["5", "video"]]);
    expect(items[0]!.caption).toBe("x");
  });

  it("the audio queue holds voice and music in chat order", () => {
    const list: Message[] = [
      msg("1", { type: "audio", attachment: att("a", "Song_one.mp3", "audio/mpeg"), caption: null }),
      msg("2", { type: "image", attachment: att("i", "i.jpg"), caption: null }),
      msg("3", { type: "voice", attachment: att("v", "v.ogg", "audio/ogg"), waveform: [] }),
    ];
    const tracks = tracksOf(list);
    expect(tracks.map((x) => [x.id, x.kind, x.title])).toEqual([["1", "music", "Song one"], ["3", "voice", ""]]);
  });
});

describe("media in the chat", () => {
  beforeEach(() => {
    localStorage.setItem("most.onboarded", "1");
    // jsdom has no media playback.
    vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(() => Promise.resolve());
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  });

  async function openChat() {
    render(() => <App core={createMockCore()} />);
    fireEvent.click(await screen.findByText("Даша"));
    await screen.findByText("Вчерашнее озеро");
  }

  it("opens the viewer on a picture, swipes with the keyboard and closes with Escape", async () => {
    await openChat();
    fireEvent.click(screen.getAllByLabelText("Открыть lake.jpg")[0]!);
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("1 из 4");
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(dialog.textContent).toContain("2 из 4"));
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    await waitFor(() => expect(dialog.textContent).toContain("1 из 4"));
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(viewer.isOpen()).toBe(false);
  });

  it("zoom buttons are offered for pictures only", async () => {
    await openChat();
    fireEvent.click(screen.getAllByLabelText("Открыть lake.jpg")[0]!);
    await screen.findByRole("dialog");
    expect(screen.getByLabelText("Увеличить")).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(screen.queryByLabelText("Увеличить")).toBeNull()); // the third item is the video
  });

  it("plays a track from the chat and shows the audio bar with speed control", async () => {
    await openChat();
    const play = (await screen.findAllByLabelText("Воспроизвести"))[0]!;
    fireEvent.click(play);
    await waitFor(() => expect(player.current()).not.toBeNull());
    const bar = await screen.findByRole("region", { name: "Сейчас играет" });
    const rate = screen.getAllByLabelText(/Скорость/)[0]!;
    fireEvent.click(rate);
    expect(player.rate()).toBe(1.5);
    fireEvent.click(within(bar).getByLabelText("Закрыть"));
    expect(player.current()).toBeNull();
  });

  it("shows round video and GIF controls", async () => {
    const { container } = render(() => <App core={createMockCore()} />);
    fireEvent.click(await screen.findByText("Даша"));
    await screen.findByText("Вчерашнее озеро");
    const round = container.querySelector(".round-box") as HTMLButtonElement;
    expect(round).toBeTruthy();
    expect(round.getAttribute("aria-pressed")).toBe("false");
    expect(container.querySelector(".media-chip")).toBeTruthy();
  });
});
