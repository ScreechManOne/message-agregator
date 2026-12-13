import { createMemo, Match, onCleanup, onMount, Show, Switch, type JSX } from "solid-js";
import { Info, CircleCheck } from "lucide-solid";
import { Wizard } from "./components/Wizard";
import { createCore } from "./core";
import type { CoreClient } from "./core/client";
import { createRoute } from "./route";
import { StoreProvider, useStore } from "./store";
import { Analytics } from "./views/Analytics";
import { ChatList } from "./views/ChatList";
import { ChatView } from "./views/ChatView";
import { Onboarding } from "./views/Onboarding";
import { Palette } from "./views/Palette";
import { ProfilePanel } from "./views/ProfilePanel";
import { Rail } from "./views/Rail";
import { Settings } from "./views/Settings";
import { QuickReply } from "./views/QuickReply";
import { ChatWindow } from "./views/ChatWindow";

export default function App(props: { core?: CoreClient }) {
  // eslint-disable-next-line solid/reactivity
  const core = props.core ?? createCore();
  return (
    <StoreProvider core={core}>
      <Routes />
    </StoreProvider>
  );
}

/** Picks the window by the URL hash: the shell opens `#/quick` and `#/chat/<id>` in their own windows. */
function Routes() {
  const route = createRoute();
  return (
    <Switch fallback={<Shell />}>
      <Match when={route().kind === "quick"}><QuickReply /></Match>
      <Match when={(route() as { conversation?: string }).conversation}>
        {(id) => <ChatWindow conversation={id()} />}
      </Match>
    </Switch>
  );
}

function Resizer(props: { onDrag: (dx: number) => void; label: string }) {
  let last = 0;
  const move = (e: PointerEvent) => { props.onDrag(e.clientX - last); last = e.clientX; };
  const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); };
  return (
    <div class="resizer" role="separator" aria-orientation="vertical" aria-label={props.label} tabindex={0}
      onPointerDown={(e) => { last = e.clientX; window.addEventListener("pointermove", move); window.addEventListener("pointerup", up); }}
      onKeyDown={(e) => { if (e.key === "ArrowLeft") props.onDrag(-16); if (e.key === "ArrowRight") props.onDrag(16); }} />
  );
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

function Shell() {
  const s = useStore();
  let composer: HTMLTextAreaElement | undefined;

  // Below 1100 px the profile panel hides; below 760 px list and chat switch like on a phone.
  const showPanel = () => s.showProfile() && s.viewport() >= 1100 && s.space() === "inbox";
  const narrow = () => s.viewport() < 760;

  const order = createMemo(() => s.visible().map((c) => c.id));
  function step(delta: number) {
    const ids = order();
    if (ids.length === 0) return;
    const i = ids.indexOf(s.selectedId() ?? "");
    void s.select(ids[clamp(i + delta, 0, ids.length - 1)] ?? null);
  }

  const onKey = (e: KeyboardEvent) => {
    const el = e.target as HTMLElement | null;
    const typing = el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable);
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); s.setPaletteOpen(!s.paletteOpen()); return; }
    if (typing || e.ctrlKey || e.metaKey || e.altKey || s.paletteOpen() || s.wizardOpen()) return;
    const c = s.selected();
    switch (e.key.toLowerCase()) {
      case "j": step(1); break;
      case "k": step(-1); break;
      case "e": if (c) s.archive(c.id); break;
      case "s": if (c) s.snooze(c.id); break;
      case "p": if (c) s.togglePin(c); break;
      case "r": if (c) { e.preventDefault(); const last = [...s.messages()].reverse().find((m) => !m.sender.is_self); if (last) s.setReplyTo(last); composer?.focus(); } break;
      default: return;
    }
  };
  onMount(() => window.addEventListener("keydown", onKey));
  onCleanup(() => window.removeEventListener("keydown", onKey));

  const inboxLike = () => s.space() === "inbox" || s.space() === "requests";
  const cols = () => {
    if (narrow()) return "var(--rail-width) 1fr";
    const parts = ["var(--rail-width)"];
    if (inboxLike()) parts.push(`${s.listWidth()}px`, "1fr");
    else parts.push("1fr");
    if (showPanel()) parts.push(`${s.panelWidth()}px`);
    return parts.join(" ");
  };

  return (
    <Show when={s.onboarded()} fallback={<Onboarding />}>
      <div class="app" style={{ "grid-template-columns": cols() }}>
        <Rail />
        <Switch>
          <Match when={inboxLike()}>
            <Show when={!narrow() || !s.mobileChatOpen()}>
              <div class="col list-col"><ChatList /><Show when={!narrow()}><Resizer label="list" onDrag={(dx) => s.setListWidth(clamp(s.listWidth() + dx, 240, 480))} /></Show></div>
            </Show>
            <Show when={!narrow() || s.mobileChatOpen()}>
              <ChatView composerRef={(el) => (composer = el)} narrow={narrow()} />
            </Show>
            <Show when={showPanel() && !narrow()}>
              <div class="col panel-col"><Resizer label="panel" onDrag={(dx) => s.setPanelWidth(clamp(s.panelWidth() - dx, 220, 400))} /><ProfilePanel /></div>
            </Show>
          </Match>
          <Match when={s.space() === "analytics"}><Analytics /></Match>
          <Match when={s.space() === "settings"}><Settings /></Match>
        </Switch>
        <Show when={s.paletteOpen()}><Palette /></Show>
        <Show when={s.wizardOpen()}>
          <Overlay onClose={() => s.setWizardOpen(false)}>
            <Wizard core={s.core} onClose={() => s.setWizardOpen(false)}
              onConnected={() => { s.setWizardOpen(false); void s.refreshAccounts(); }} />
          </Overlay>
        </Show>
        <Show when={s.toast()}>
          {(tt) => <div class="toast" role="status">{tt().kind === "ok" ? <CircleCheck size={16} /> : <Info size={16} />} {tt().text}</div>}
        </Show>
      </div>
    </Show>
  );
}

function Overlay(props: { onClose: () => void; children: JSX.Element }) {
  return (
    <div class="overlay" onClick={() => props.onClose()} onKeyDown={(e) => e.key === "Escape" && props.onClose()}>
      <div class="modal" onClick={(e) => e.stopPropagation()}>{props.children}</div>
    </div>
  );
}
