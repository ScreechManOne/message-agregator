import { createEffect, createSignal, For, on, Show, untrack } from "solid-js";
import { Heart, Paperclip, SendHorizontal, X } from "lucide-solid";
import type {
  AccountId,
  AttachmentUpload,
  ConnectedAccount,
  Conversation,
  Message,
  OutgoingMessage,
} from "../bindings/types";
import { t } from "../i18n";
import { ChannelSwitcher } from "./ChannelSwitcher";

const EMOJI = ["👍", "❤️", "😂", "🎉", "🙏", "👀"];

export function Composer(props: {
  conversation: Conversation;
  /** Accounts the user may answer through. */
  channels: ConnectedAccount[];
  replyTo: Message | null;
  onCancelReply: () => void;
  onSend: (msg: OutgoingMessage) => void;
  ref?: (el: HTMLTextAreaElement) => void;
}) {
  const [account, setAccount] = createSignal<AccountId>(untrack(() => props.conversation.account));
  const [text, setText] = createSignal("");
  const [subject, setSubject] = createSignal("");
  const [files, setFiles] = createSignal<AttachmentUpload[]>([]);
  const [emojiOpen, setEmojiOpen] = createSignal(false);
  let fileInput: HTMLInputElement | undefined;

  createEffect(
    on(
      () => props.conversation.id,
      () => {
        setAccount(props.conversation.account);
        setText("");
        setSubject("");
        setFiles([]);
      },
    ),
  );

  const isMail = () => props.channels.find((a) => a.id === account())?.service === "email";
  const canSend = () => text().trim() !== "" || files().length > 0;

  function send() {
    if (!canSend()) return;
    const body: OutgoingMessage["body"] = isMail()
      ? {
          type: "email",
          subject: subject() || (props.replyTo ? `Re: ${props.conversation.title}` : props.conversation.title),
          text: text(),
          to: [],
          cc: [],
        }
      : { type: "text", text: text() };
    props.onSend({
      body,
      attachments: files(),
      reply_to: props.replyTo?.id ?? null,
      via_account: account() === props.conversation.account ? null : account(),
      client_txn_id: crypto.randomUUID(),
    });
    setText("");
    setFiles([]);
    setSubject("");
  }

  return (
    <div class="composer">
      <Show when={props.replyTo}>
        {(r) => (
          <div class="reply-bar">
            <span>{t("chat.replyTo", { name: r().sender.display_name })}</span>
            <button type="button" class="icon-btn" aria-label={t("chat.cancel")} onClick={props.onCancelReply}>
              <X size={14} />
            </button>
          </div>
        )}
      </Show>
      <Show when={isMail()}>
        <input
          class="subject-input"
          placeholder={t("composer.subject")}
          aria-label={t("composer.subject")}
          value={subject()}
          onInput={(e) => setSubject(e.currentTarget.value)}
        />
      </Show>
      <Show when={files().length > 0}>
        <ul class="chips">
          <For each={files()}>
            {(f, i) => (
              <li class="chip">
                {f.name ?? f.path}
                <button type="button" class="icon-btn" aria-label={t("chat.cancel")} onClick={() => setFiles((fs) => fs.filter((_, j) => j !== i()))}>
                  <X size={12} />
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <div class="composer-row">
        <ChannelSwitcher options={props.channels} value={account()} onChange={setAccount} />
        <textarea
          ref={(el) => props.ref?.(el)}
          rows={1}
          placeholder={t("composer.placeholder")}
          aria-label={t("composer.placeholder")}
          value={text()}
          onInput={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
        />
        <div class="emoji-wrap">
          <button type="button" class="icon-btn" aria-label={t("composer.emoji")} aria-expanded={emojiOpen()} onClick={() => setEmojiOpen(!emojiOpen())}>
            <Heart size={18} />
          </button>
          <Show when={emojiOpen()}>
            <div class="menu emoji-menu">
              <For each={EMOJI}>
                {(e) => (
                  <button type="button" class="emoji-btn" onClick={() => { setText((v) => v + e); setEmojiOpen(false); }}>
                    {e}
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
        <button type="button" class="icon-btn" aria-label={t("composer.attach")} onClick={() => fileInput?.click()}>
          <Paperclip size={18} />
        </button>
        <input
          ref={fileInput}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            const picked = Array.from(e.currentTarget.files ?? []).map((f) => ({
              path: (f as File & { path?: string }).path ?? f.name,
              name: f.name,
              mime: f.type || null,
            }));
            setFiles((fs) => [...fs, ...picked]);
            e.currentTarget.value = "";
          }}
        />
        <button type="button" class="send-btn" aria-label={t("composer.send")} disabled={!canSend()} onClick={send}>
          <SendHorizontal size={18} />
        </button>
      </div>
    </div>
  );
}
