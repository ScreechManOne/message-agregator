// Sample media for the in-browser mock: pictures are drawn as SVG, audio is a synthesized WAV,
// video is recorded from a canvas when the browser can (otherwise the player shows the poster).
import type { MediaFile, MediaId, MediaVariant } from "../bindings/types";

const TEAL = "#44BBA4";
const LIGHT = "#E7E5DF";
const GRAY = "#D3D0CB";
const GRAPHITE = "#393E41";

function svg(seed: number, w: number, h: number, round = false): string {
  const dark = seed % 2 === 1;
  const bg = dark ? GRAPHITE : TEAL;
  const fg = dark ? GRAY : GRAPHITE;
  const r = Math.min(w, h) / 6;
  const art = round
    ? `<circle cx='${w * 0.5}' cy='${h * 0.42}' r='${r * 1.4}' fill='${fg}'/><rect x='${w * 0.2}' y='${h * 0.68}' width='${w * 0.6}' height='${h * 0.5}' fill='${fg}'/>`
    : `<circle cx='${w * (0.25 + (seed % 5) * 0.1)}' cy='${h * 0.35}' r='${r}' fill='${fg}'/><path d='M0 ${h} L${w * 0.35} ${h * 0.55} L${w * 0.6} ${h * 0.8} L${w * 0.8} ${h * 0.6} L${w} ${h * 0.85} V${h} Z' fill='${LIGHT}' opacity='0.55'/>`;
  const markup = `<svg xmlns='http://www.w3.org/2000/svg' width='${w}' height='${h}' viewBox='0 0 ${w} ${h}'><rect width='${w}' height='${h}' fill='${bg}'/>${art}</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(markup)}`;
}

function wav(seconds: number): string {
  const rate = 16000;
  const n = rate * seconds;
  const buf = new ArrayBuffer(44 + n * 2);
  const v = new DataView(buf);
  const str = (o: number, s: string) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  str(0, "RIFF");
  v.setUint32(4, 36 + n * 2, true);
  str(8, "WAVEfmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  str(36, "data");
  v.setUint32(40, n * 2, true);
  const notes = [261.63, 329.63, 392, 523.25];
  for (let i = 0; i < n; i++) {
    const t = i / rate;
    const note = notes[Math.floor(t * 4) % notes.length]!;
    const fade = 1 - ((t * 4) % 1);
    v.setInt16(44 + i * 2, Math.sin(t * note * 2 * Math.PI) * fade * 0.35 * 32767, true);
  }
  return URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
}

/** A short moving clip drawn on a canvas and recorded; rejects where recording is unavailable. */
async function video(seed: number, size: number): Promise<string> {
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = Math.round(size * 0.5625);
  if (typeof MediaRecorder === "undefined" || !canvas.captureStream) throw new Error("no recorder");
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  const rec = new MediaRecorder(canvas.captureStream(15), { mimeType: "video/webm" });
  const chunks: Blob[] = [];
  rec.ondataavailable = (e) => chunks.push(e.data);
  const done = new Promise<string>((resolve) => {
    rec.onstop = () => resolve(URL.createObjectURL(new Blob(chunks, { type: "video/webm" })));
  });
  const t0 = performance.now();
  rec.start();
  const draw = () => {
    const t = (performance.now() - t0) / 1000;
    ctx.fillStyle = seed % 2 ? GRAPHITE : TEAL;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = seed % 2 ? GRAY : GRAPHITE;
    ctx.beginPath();
    ctx.arc(canvas.width * (0.2 + 0.6 * Math.abs(Math.sin(t * 2))), canvas.height * 0.5, canvas.height * 0.18, 0, 7);
    ctx.fill();
    if (t < 1.5) requestAnimationFrame(draw);
    else rec.stop();
  };
  draw();
  return done;
}

const seedOf = (id: string) => [...id].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 1000, 7);

export async function mockMedia(id: MediaId, variant: MediaVariant): Promise<MediaFile> {
  const seed = seedOf(id);
  let path: string;
  let outMime: string;
  if (id.startsWith("mock:image:") || (id.startsWith("mock:video:") && variant.type === "thumbnail")) {
    const [w, h] = variant.type === "thumbnail" ? [variant.width, variant.height] : [1200, 800];
    path = svg(seed, w, h, id.includes(":round"));
    outMime = "image/svg+xml";
  } else if (id.startsWith("mock:audio:")) {
    path = wav(8);
    outMime = "audio/wav";
  } else if (id.startsWith("mock:video:")) {
    path = await video(seed, 480);
    outMime = "video/webm";
  } else {
    throw { code: "not_found", message: "no such sample" };
  }
  return { path, mime: outMime, size_bytes: path.length };
}
