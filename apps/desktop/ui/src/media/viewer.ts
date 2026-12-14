import { createRoot, createSignal } from "solid-js";
import type { Attachment, Message, MessageBody } from "../bindings/types";

export interface ViewerItem {
  message: Message;
  kind: "image" | "video" | "gif";
  attachment: Attachment;
  thumbnail: { id: string; mime: string } | null;
  caption: string | null;
}

/** Pictures, videos and GIFs of a conversation, in order. Round videos play in the chat. */
export function viewerItems(messages: Message[]): ViewerItem[] {
  const out: ViewerItem[] = [];
  for (const message of messages) {
    const b: MessageBody = message.body;
    if (b.type === "image") {
      out.push({ message, kind: "image", attachment: b.attachment, thumbnail: null, caption: b.caption ?? null });
    } else if (b.type === "video" && b.kind !== "round") {
      out.push({
        message,
        kind: b.kind === "gif" ? "gif" : "video",
        attachment: b.attachment,
        thumbnail: b.thumbnail ? { id: b.thumbnail, mime: "image/jpeg" } : null,
        caption: b.caption ?? null,
      });
    }
  }
  return out;
}

function create() {
  const [items, setItems] = createSignal<ViewerItem[]>([]);
  const [index, setIndex] = createSignal<number | null>(null);
  return {
    items,
    index,
    isOpen: () => index() !== null,
    open(list: ViewerItem[], messageId: string) {
      const i = list.findIndex((x) => x.message.id === messageId);
      if (i < 0) return;
      setItems(list);
      setIndex(i);
    },
    close: () => setIndex(null),
    go(delta: number) {
      const i = index();
      if (i === null) return;
      const n = i + delta;
      if (n >= 0 && n < items().length) setIndex(n);
    },
  };
}

export const viewer = createRoot(create);
