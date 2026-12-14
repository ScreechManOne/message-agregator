import {
  batch,
  createContext,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  useContext,
  type JSX,
} from "solid-js";
import type {
  AccountId,
  ConnectedAccount,
  Conversation,
  ConversationAction,
  ConversationId,
  CoreEvent,
  Folder,
  Message,
  ServiceKind,
  SessionInfo,
} from "./bindings/types";
import { t } from "./i18n";
import { applyThemeCss, resolveMode } from "./themeApply";
import type { CoreClient } from "./core/client";

export type Space = "inbox" | "requests" | "analytics" | "settings";
export type ThemeChoice = "system" | "light" | "dark";

const load = (k: string, d: string) => localStorage.getItem(k) ?? d;

function createAppStore(core: CoreClient) {
  const [onboarded, setOnboarded] = createSignal(load("most.onboarded", "") === "1");
  const [accounts, setAccounts] = createSignal<ConnectedAccount[]>([]);
  const [conversations, setConversations] = createSignal<Conversation[]>([]);
  const [folders, setFolders] = createSignal<Folder[]>([]);
  const [space, setSpace] = createSignal<Space>("inbox");
  const [serviceFilter, setServiceFilter] = createSignal<ServiceKind | null>(null);
  const [folderFilter, setFolderFilter] = createSignal<string>("inbox");
  const [unreadOnly, setUnreadOnly] = createSignal(false);
  const [selectedId, setSelectedId] = createSignal<ConversationId | null>(null);
  const [messages, setMessages] = createSignal<Message[]>([]);
  const [loadingList, setLoadingList] = createSignal(true);
  const [loadingChat, setLoadingChat] = createSignal(false);
  const [replyTo, setReplyTo] = createSignal<Message | null>(null);
  const [showProfile, setShowProfile] = createSignal(load("most.profile", "1") === "1");
  const [paletteOpen, setPaletteOpen] = createSignal(false);
  const [wizardOpen, setWizardOpen] = createSignal(false);
  const [toast, setToast] = createSignal<{ kind: "ok" | "error"; text: string } | null>(null);
  const [theme, setThemeSignal] = createSignal<ThemeChoice>(load("most.theme", "system") as ThemeChoice);
  const [listWidth, setListWidth] = createSignal(Number(load("most.listWidth", "320")));
  const [panelWidth, setPanelWidth] = createSignal(Number(load("most.panelWidth", "280")));
  const [viewport, setViewport] = createSignal(window.innerWidth);
  const [session, setSession] = createSignal<SessionInfo | null>(null);
  const [mobileChatOpen, setMobileChatOpen] = createSignal(false);

  const onResize = () => setViewport(window.innerWidth);
  window.addEventListener("resize", onResize);
  onCleanup(() => window.removeEventListener("resize", onResize));

  const accountById = (id: AccountId) => accounts().find((a) => a.id === id);
  /** Several accounts of one service need a label next to the badge. */
  const needsAccountLabel = (service: ServiceKind) =>
    accounts().filter((a) => a.service === service).length > 1;

  const isPinned = (c: Conversation) => c.pinned;
  const isRequest = (c: Conversation) => c.is_request;
  /** Archived and snoozed chats carry these folder ids from the core. */
  const isHidden = (c: Conversation) => c.folders.includes("archived") || c.folders.includes("snoozed");

  const visible = createMemo(() => {
    const sp = space();
    return conversations()
      .filter((c) => {
        if (isHidden(c)) return false;
        if (sp === "requests") return isRequest(c);
        if (isRequest(c)) return false;
        if (serviceFilter() && c.service !== serviceFilter()) return false;
        const f = folderFilter();
        if (f !== "inbox" && !c.folders.includes(f)) return false;
        if (unreadOnly() && c.unread_count === 0) return false;
        return true;
      })
      .sort((a, b) => Number(isPinned(b)) - Number(isPinned(a)) || b.last_activity - a.last_activity);
  });

  const requestCount = createMemo(() => conversations().filter((c) => isRequest(c)).length);
  const selected = createMemo(() => conversations().find((c) => c.id === selectedId()) ?? null);

  async function refreshConversations() {
    const list = await core.listConversations({ unread_only: false });
    batch(() => {
      setConversations(list);
      setLoadingList(false);
    });
  }

  async function refreshAccounts() {
    setAccounts(await core.listAccounts());
  }

  /** Looks for a saved session on start: without one the login screen takes over. */
  async function boot() {
    const current = await core.currentSession().catch(() => null);
    setSession(current);
    if (!current) {
      setOnboarded(false);
      return;
    }
    await init();
  }

  /** Called by the login screen once the server accepted the user. */
  async function afterLogin(info: SessionInfo) {
    setSession(info);
    await init();
  }

  async function logout() {
    await core.logoutServer();
    localStorage.removeItem("most.onboarded");
    setSession(null);
    setConversations([]);
    setAccounts([]);
    setSelectedId(null);
    setOnboarded(false);
  }

  async function init() {
    const [, f] = await Promise.all([refreshAccounts(), core.listFolders(), refreshConversations()]).then(
      (r) => [r[0], r[1]] as const,
    );
    setFolders(f);
  }

  async function select(id: ConversationId | null) {
    batch(() => {
      setSelectedId(id);
      setReplyTo(null);
      setMessages([]);
      setMobileChatOpen(id !== null);
    });
    if (!id) return;
    setLoadingChat(true);
    const page = await core.getTimeline(id, null, 50);
    if (selectedId() !== id) return;
    batch(() => {
      setMessages(page.messages);
      setLoadingChat(false);
    });
    const last = page.messages[page.messages.length - 1];
    const conv = conversations().find((c) => c.id === id);
    if (last && conv && conv.unread_count > 0 && !conv.is_request) {
      await core.markRead(id, last.id);
      setConversations((cs) => cs.map((c) => (c.id === id ? { ...c, unread_count: 0 } : c)));
    }
  }

  function onEvent(e: CoreEvent) {
    switch (e.type) {
      case "conversation_updated":
        setConversations((cs) =>
          cs.some((c) => c.id === e.conversation.id)
            ? cs.map((c) => (c.id === e.conversation.id ? e.conversation : c))
            : [e.conversation, ...cs],
        );
        break;
      case "message_received":
        if (e.message.conversation === selectedId()) setMessages((ms) => [...ms, e.message]);
        break;
      case "message_status_changed":
        if (e.conversation === selectedId())
          setMessages((ms) => ms.map((m) => (m.id === e.message ? { ...m, status: e.status } : m)));
        break;
      case "account_state_changed":
        setAccounts((as) => as.map((a) => (a.id === e.account ? { ...a, state: e.state } : a)));
        break;
      default:
        break;
    }
  }
  // eslint-disable-next-line solid/reactivity
  const off = core.subscribe(onEvent);
  onCleanup(off);

  function flash(kind: "ok" | "error", text: string) {
    setToast({ kind, text });
    setTimeout(() => setToast(null), 3500);
  }

  function setTheme(v: ThemeChoice) {
    localStorage.setItem("most.theme", v);
    setThemeSignal(v);
  }
  createEffect(() => {
    // Resolved light/dark for theme authors: `:root[data-mode="dark"]`.
    document.documentElement.setAttribute("data-mode", resolveMode(theme()));
  });
  // Community theme: "" is the built-in one. A theme that fails to load falls back to it.
  const [communityTheme, setCommunityTheme] = createSignal(load("most.communityTheme", ""));
  async function selectCommunityTheme(id: string) {
    try {
      applyThemeCss(id === "" ? null : await core.themes.css(id));
      localStorage.setItem("most.communityTheme", id);
      setCommunityTheme(id);
    } catch (e) {
      applyThemeCss(null);
      localStorage.setItem("most.communityTheme", "");
      setCommunityTheme("");
      const message = (e as { message?: string })?.message ?? String(e);
      flash("error", t("themes.failed", { e: message }));
    }
  }
  createEffect(() => {
    const root = document.documentElement;
    if (theme() === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", theme());
  });
  createEffect(() => localStorage.setItem("most.listWidth", String(listWidth())));
  createEffect(() => localStorage.setItem("most.panelWidth", String(panelWidth())));
  createEffect(() => localStorage.setItem("most.profile", showProfile() ? "1" : "0"));

  function finishOnboarding() {
    localStorage.setItem("most.onboarded", "1");
    setOnboarded(true);
  }

  /** Sends a list action to the core and puts the answer into the list. */
  async function act(id: ConversationId, action: ConversationAction) {
    try {
      const updated = await core.updateConversation(id, action);
      setConversations((cs) =>
        updated ? cs.map((c) => (c.id === id ? updated : c)) : cs.filter((c) => c.id !== id),
      );
    } catch (e) {
      flash("error", (e as { message?: string })?.message ?? String(e));
    }
  }
  const leave = (id: ConversationId) => {
    if (selectedId() === id) void select(null);
  };
  /** Next 09:00 local time: snoozed chats come back then. */
  const nextMorning = () => {
    const d = new Date();
    d.setHours(9, 0, 0, 0);
    if (d.getTime() <= Date.now()) d.setDate(d.getDate() + 1);
    return d.getTime();
  };

  return {
    core, onboarded, finishOnboarding, session, afterLogin, logout, boot,
    accounts, refreshAccounts, accountById, needsAccountLabel,
    conversations, folders, visible, requestCount, selected, selectedId, select,
    space, setSpace, serviceFilter, setServiceFilter, folderFilter, setFolderFilter,
    unreadOnly, setUnreadOnly,
    messages, setMessages, loadingList, loadingChat, replyTo, setReplyTo,
    showProfile, setShowProfile, paletteOpen, setPaletteOpen, wizardOpen, setWizardOpen,
    toast, flash, theme, setTheme, communityTheme, selectCommunityTheme,
    listWidth, setListWidth, panelWidth, setPanelWidth, viewport,
    mobileChatOpen, setMobileChatOpen,
    isPinned, isRequest, init, refreshConversations,
    archive: (id: ConversationId) => { leave(id); void act(id, { type: "archive", archived: true }); },
    snooze: (id: ConversationId) => { leave(id); void act(id, { type: "snooze", until: nextMorning() }); },
    togglePin: (c: Conversation) => void act(c.id, { type: "pin", pinned: !c.pinned }),
    accept: (id: ConversationId) => void act(id, { type: "accept" }),
    ignore: (id: ConversationId) => { leave(id); void act(id, { type: "decline" }); },
    markConversationRead: (id: ConversationId) =>
      setConversations((cs) => cs.map((c) => (c.id === id ? { ...c, unread_count: 0 } : c))),
  };
}

export type AppStore = ReturnType<typeof createAppStore>;
const Ctx = createContext<AppStore>();

export function StoreProvider(props: { core: CoreClient; children: JSX.Element }) {
  // eslint-disable-next-line solid/reactivity
  const store = createAppStore(props.core);
  void store.boot();
  if (store.communityTheme() !== "") void store.selectCommunityTheme(store.communityTheme());
  return <Ctx.Provider value={store}>{props.children}</Ctx.Provider>;
}

export function useStore(): AppStore {
  const s = useContext(Ctx);
  if (!s) throw new Error("StoreProvider is missing");
  return s;
}
