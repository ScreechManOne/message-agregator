// In-browser mock of the core, used in development and in tests.
import type {
  ConnectedAccount,
  Contact,
  Conversation,
  CoreEvent,
  Folder,
  LoginStep,
  Message,
  MessageBody,
  Participant,
  ServiceKind,
} from "../bindings/types";
import type { CoreClient, LoginInput } from "./client";
import { mockMedia } from "./mockMedia";
import { createMockThemes } from "./mockThemes";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

const me: Participant = { display_name: "Я", external_id: "me", is_self: true };
const person = (name: string, id: string, contact?: string): Participant => ({
  display_name: name,
  external_id: id,
  is_self: false,
  contact: contact ?? null,
});

export function createMockCore(now: number = Date.now()): CoreClient {
  const accounts: ConnectedAccount[] = [
    acc("a-mail-personal", "email", "timur@example.org", now - 30 * DAY),
    acc("a-mail-work", "email", "t.sidorov@company.ru", now - 20 * DAY),
    acc("a-tg", "telegram", "+7 900 ··· 12 34", now - 10 * DAY),
    acc("a-wa", "whatsapp", "+7 911 ··· 56 78", now - 9 * DAY),
    acc("a-dc", "discord", "timur#2041", now - 5 * DAY),
    acc("a-slack", "slack", "workspace «Команда»", now - 3 * DAY),
  ];

  const text = (t: string): MessageBody => ({ type: "text", text: t });
  const mail = (subject: string, t: string, html?: string): MessageBody => ({
    type: "email",
    subject,
    text: t,
    html: html ?? null,
    to: [{ address: "timur@example.org", name: "Тимур" }],
    cc: [],
    attachments: [],
  });
  let idc = 0;
  const msg = (
    conv: string,
    sender: Participant,
    ago: number,
    body: MessageBody,
    extra: Partial<Message> = {},
  ): Message => ({
    id: `m${++idc}`,
    conversation: conv,
    sender,
    timestamp: now - ago,
    body,
    reply_to: null,
    reactions: [],
    edited: false,
    status: sender.is_self ? "read" : "delivered",
    ...extra,
  });

  const anna = person("Анна Смирнова", "anna", "c-anna");
  const longMail =
    "Добрый день, Тимур!\n\nВысылаю обновлённый договор и акт за ноябрь. Прошу посмотреть пункты 3.2 и 5.1: мы изменили сроки оплаты до десяти рабочих дней и добавили ответственность сторон при просрочке. Если возражений нет, подпишем в четверг и отправим оригиналы курьером.\n\nТакже прикладываю график платежей на первый квартал и список контактных лиц со стороны заказчика. Если нужны правки, напишите, созвонимся в удобное время.\n\nС уважением,\nОльга Новикова\nООО «Вектор»";
  const html =
    '<div style="font-family:sans-serif"><h3>Договор и акт за ноябрь</h3><p>Добрый день, Тимур!</p><table border="1" cellpadding="6"><tr><th>Пункт</th><th>Изменение</th></tr><tr><td>3.2</td><td>Оплата до 10 рабочих дней</td></tr><tr><td>5.1</td><td>Ответственность при просрочке</td></tr></table><p>С уважением, Ольга Новикова</p></div>';

  const timelines = new Map<string, Message[]>([
    [
      "c-anna-tg",
      [
        msg("c-anna-tg", anna, DAY + 3 * HOUR, text("Привет! Скинешь договор?")),
        msg("c-anna-tg", me, DAY + 2 * HOUR, text("Да, отправил тебе на почту.")),
        msg("c-anna-tg", anna, 5 * HOUR, text("Получила, спасибо! Посмотрю вечером."), {
          reactions: [{ emoji: "👍", count: 1, by_me: false }],
        }),
        msg("c-anna-tg", me, 4 * HOUR, text("Отлично. Если что, звони.")),
        msg("c-anna-tg", anna, 3 * HOUR, {
          type: "notice",
          kind: "missed_call",
          text: "Пропущенный звонок",
        }),
        msg("c-anna-tg", anna, 12 * MIN, text("Скинешь договор ещё раз? Не нашла в почте.")),
      ],
    ],
    [
      "c-olga-mail",
      [
        msg("c-olga-mail", person("Ольга Новикова", "olga@vektor.ru"), 2 * HOUR, mail("Договор и акт за ноябрь", longMail, html)),
        msg("c-olga-mail", me, HOUR, mail("Re: Договор и акт за ноябрь", "Ольга, добрый день! Смотрю, отвечу до вечера."), { status: "sent" }),
      ],
    ],
    [
      "c-dev-slack",
      [
        msg("c-dev-slack", person("Игорь", "igor"), 6 * HOUR, text("Деплой прошёл, мониторю метрики.")),
        msg("c-dev-slack", person("Марина", "marina"), 5 * HOUR, text("Отлично, спасибо!"), {
          reactions: [{ emoji: "🎉", count: 3, by_me: true }],
        }),
      ],
    ],
    [
      "c-mom-wa",
      [
        msg("c-mom-wa", person("Мама", "mom"), 8 * HOUR, text("Позвони вечером, когда освободишься.")),
        msg("c-mom-wa", me, 7 * HOUR, text("Хорошо, наберу после работы."), { status: "delivered" }),
        msg("c-mom-wa", person("Мама", "mom"), 40 * MIN, { type: "notice", kind: "incoming_call", text: "Входящий звонок" }),
      ],
    ],
    [
      "c-game-dc",
      [msg("c-game-dc", person("Макс", "max"), 2 * DAY, text("Сегодня в 21:00 играем?"))],
    ],
    [
      "c-news-mail",
      [msg("c-news-mail", person("Дайджест", "digest@news.example"), 3 * DAY, mail("Неделя в технологиях", "Главные новости недели: Rust 2027, обновления Tauri и выпуск нового ядра Matrix."))],
    ],
    [
      "c-unknown-tg",
      [msg("c-unknown-tg", person("Неизвестный", "unk1"), 20 * MIN, text("Здравствуйте! Видел ваш проект, можно задать вопрос?"))],
    ],
    [
      "c-media-tg",
      (() => {
        const dasha = person("Даша", "dasha");
        const att = (id: string, name: string, mime: string, size_bytes: number, w: number | null, h: number | null, duration_ms: number | null) => ({
          id, name, mime, size_bytes, width: w, height: h, duration_ms,
        });
        return [
          msg("c-media-tg", dasha, 50 * MIN, { type: "image", attachment: att("mock:image:1", "lake.jpg", "image/jpeg", 2_400_000, 1200, 800, null), caption: "Вчерашнее озеро" }),
          msg("c-media-tg", dasha, 48 * MIN, { type: "image", attachment: att("mock:image:2", "hills.jpg", "image/jpeg", 1_900_000, 800, 1000, null), caption: null }),
          msg("c-media-tg", me, 40 * MIN, text("Красота! Пришли видео, если есть.")),
          msg("c-media-tg", dasha, 30 * MIN, { type: "video", attachment: att("mock:video:1", "trip.mp4", "video/mp4", 12_000_000, 1280, 720, 42_000), caption: "Поездка", kind: "video", thumbnail: "mock:video:thumb1" }),
          msg("c-media-tg", dasha, 20 * MIN, { type: "video", attachment: att("mock:video:2", "round.mp4", "video/mp4", 900_000, 384, 384, 14_000), caption: null, kind: "round", thumbnail: "mock:video:round1" }),
          msg("c-media-tg", dasha, 18 * MIN, { type: "video", attachment: att("mock:video:3", "wave.mp4", "video/mp4", 300_000, 480, 270, 3_000), caption: null, kind: "gif", thumbnail: "mock:video:thumb3" }),
          msg("c-media-tg", dasha, 10 * MIN, { type: "audio", attachment: att("mock:audio:1", "Утренний_плейлист.mp3", "audio/mpeg", 3_400_000, null, null, 8_000), caption: null }),
          msg("c-media-tg", dasha, 5 * MIN, { type: "voice", attachment: att("mock:audio:2", "voice.ogg", "audio/ogg", 48_000, null, null, 8_000), waveform: Array.from({ length: 48 }, (_, i) => 40 + ((i * 53) % 200)) }),
        ];
      })(),
    ],
    [
      "c-spam-wa",
      [msg("c-spam-wa", person("+7 999 ··· 00 11", "unk2"), 2 * HOUR, text("Привет, это по поводу вашего объявления."))],
    ],
  ]);

  const conv = (
    id: string,
    title: string,
    service: ServiceKind,
    account: string,
    kind: Conversation["kind"],
    extra: Partial<Conversation> = {},
  ): Conversation => {
    const list = timelines.get(id) ?? [];
    const last = list[list.length - 1];
    const preview =
      last?.body.type === "text" || last?.body.type === "notice"
        ? last.body.text
        : last?.body.type === "email"
          ? last.body.subject
          : last?.body.type === "voice"
            ? "Голосовое сообщение"
            : null;
    return {
      id,
      title,
      service,
      account,
      kind,
      avatar: null,
      last_message_preview: preview,
      last_activity: last?.timestamp ?? now,
      unread_count: 0,
      pinned: false,
      is_request: false,
      folders: ["inbox"],
      ...extra,
    };
  };

  const conversations: Conversation[] = [
    conv("c-anna-tg", "Анна Смирнова", "telegram", "a-tg", "direct", { unread_count: 2, pinned: true }),
    conv("c-olga-mail", "Договор и акт за ноябрь", "email", "a-mail-work", "email_thread", { unread_count: 1 }),
    conv("c-dev-slack", "#dev", "slack", "a-slack", "channel", { folders: ["inbox", "work"] }),
    conv("c-mom-wa", "Мама", "whatsapp", "a-wa", "direct", { unread_count: 1, folders: ["inbox", "family"] }),
    conv("c-game-dc", "Макс", "discord", "a-dc", "direct"),
    conv("c-news-mail", "Неделя в технологиях", "email", "a-mail-personal", "email_thread"),
    conv("c-unknown-tg", "Неизвестный", "telegram", "a-tg", "direct", { unread_count: 1, is_request: true, folders: ["requests"] }),
    conv("c-media-tg", "Даша", "telegram", "a-tg", "direct"),
    conv("c-spam-wa", "+7 999 ··· 00 11", "whatsapp", "a-wa", "direct", { unread_count: 1, is_request: true, folders: ["requests"] }),
  ];

  const contacts: Contact[] = [
    {
      id: "c-anna",
      display_name: "Анна Смирнова",
      identities: [
        { service: "telegram", account: "a-tg", external_id: "anna", handle: "@anna_s" },
        { service: "email", account: "a-mail-personal", external_id: "anna@example.org", handle: "anna@example.org" },
      ],
    },
  ];

  const folders: Folder[] = [
    { id: "inbox", name: "Входящие", unread_count: 4 },
    { id: "requests", name: "Запросы", unread_count: 2 },
    { id: "work", name: "Работа", unread_count: 0, rule: { name: "Работа", match_all: true, conditions: [{ type: "service", service: "slack" }] } },
    { id: "family", name: "Семья", unread_count: 1, rule: { name: "Семья", match_all: true, conditions: [{ type: "pinned" }] } },
  ];

  const listeners = new Set<(e: CoreEvent) => void>();
  const emit = (e: CoreEvent) => listeners.forEach((l) => l(e));
  const logins = new Map<string, { service: ServiceKind; flow: string }>();
  let loginCounter = 0;

  return {
    themes: createMockThemes(),
    async defaultServerUrl() {
      return "https://most.example.org";
    },
    async currentSession() {
      return { user: "u1", display_name: "demo", server_url: "https://most.example.org" };
    },
    async registerServer(login) {
      if (!login.password) throw { code: "invalid_input", message: "Введите пароль" };
      return { user: "u1", display_name: login.email.split("@")[0] ?? "user", server_url: login.server_url };
    },
    async logoutServer() {},
    async listServices() {
      return [];
    },
    async updateConversation(conversation, action) {
      const c = conversations.find((x) => x.id === conversation);
      if (!c) throw { code: "not_found", message: "Чат не найден" };
      const set = (id: string, on: boolean) => {
        c.folders = c.folders.filter((f) => f !== id);
        if (on) c.folders.push(id);
      };
      switch (action.type) {
        case "pin": c.pinned = action.pinned; break;
        case "archive": set("archived", action.archived); break;
        case "snooze": set("snoozed", action.until !== null); break;
        case "accept": c.is_request = false; break;
        case "decline": conversations.splice(conversations.indexOf(c), 1); return null;
      }
      return { ...c };
    },
    async loginServer(login) {
      if (!login.password) throw { code: "invalid_input", message: "Введите пароль" };
      return { user: "u1", display_name: login.email.split("@")[0] ?? "user", server_url: login.server_url };
    },
    async listConversations(filter) {
      return conversations.filter((c) => {
        if (filter.folder && !c.folders.includes(filter.folder)) return false;
        if (filter.service && c.service !== filter.service) return false;
        if (filter.account && c.account !== filter.account) return false;
        if (filter.unread_only && c.unread_count === 0) return false;
        if (filter.requests === true && !c.is_request) return false;
        if (filter.requests === false && c.is_request) return false;
        return true;
      });
    },
    async getTimeline(conversation) {
      return { messages: [...(timelines.get(conversation) ?? [])], has_more: false };
    },
    async sendMessage(conversationId, outgoing) {
      const body: MessageBody =
        outgoing.body.type === "text"
          ? outgoing.body
          : { ...outgoing.body, html: outgoing.body.html ?? null, attachments: [] };
      const m = msg(conversationId, me, 0, body, {
        status: "sending",
        reply_to: outgoing.reply_to ?? null,
      });
      timelines.set(conversationId, [...(timelines.get(conversationId) ?? []), m]);
      for (const [status, delay] of [["sent", 300], ["delivered", 1200]] as const) {
        setTimeout(
          () => emit({ type: "message_status_changed", conversation: conversationId, message: m.id, status }),
          delay,
        );
      }
      return m;
    },
    async react(conversationId, messageId, emoji, present) {
      const m = timelines.get(conversationId)?.find((x) => x.id === messageId);
      if (!m) return;
      const r = m.reactions.find((x) => x.emoji === emoji);
      if (r) {
        r.count += present ? 1 : -1;
        r.by_me = present;
        m.reactions = m.reactions.filter((x) => x.count > 0);
      } else if (present) {
        m.reactions.push({ emoji, count: 1, by_me: true });
      }
    },
    async markRead(conversationId) {
      const c = conversations.find((x) => x.id === conversationId);
      if (c) c.unread_count = 0;
    },
    async search(query) {
      const q = query.text.trim().toLowerCase();
      if (!q) return [];
      const hits = [];
      for (const [conversation, list] of timelines) {
        const c = conversations.find((x) => x.id === conversation);
        for (const m of list) {
          const t = m.body.type === "text" || m.body.type === "notice" || m.body.type === "email" ? m.body.text : "";
          if (c && t.toLowerCase().includes(q)) {
            hits.push({ conversation, message: m.id, service: c.service, snippet: t.slice(0, 120), timestamp: m.timestamp, score: 1 });
          }
        }
      }
      return hits;
    },
    async listAccounts() {
      return [...accounts];
    },
    async startConnect(service, flow) {
      const login = `l${++loginCounter}`;
      logins.set(login, { service, flow });
      return { login, step: firstStep(service, flow) };
    },
    async submitLoginStep(login, input: LoginInput) {
      const l = logins.get(login);
      if (!l) throw { code: "connector", message: "Вход не найден" };
      const step = nextStep(l.service, l.flow, input);
      if (step.type === "complete") {
        accounts.push(step.account);
        logins.delete(login);
      }
      return step;
    },
    async disconnectAccount(account) {
      const i = accounts.findIndex((a) => a.id === account);
      if (i >= 0) accounts.splice(i, 1);
    },
    async listContacts() {
      return contacts;
    },
    async listFolders() {
      return folders;
    },
    async getMedia(media, variant) {
      return mockMedia(media, variant);
    },
    async exportChat(conversation, _format, path) {
      return { path, message_count: timelines.get(conversation)?.length ?? 0 };
    },
    subscribe(handler) {
      listeners.add(handler);
      return () => listeners.delete(handler);
    },
  };

  function firstStep(service: ServiceKind, flow: string): LoginStep {
    if (service === "email")
      return {
        type: "user_input",
        fields: [
          { id: "address", label: "Адрес почты", kind: "email", required: true },
          { id: "app_password", label: "Пароль приложения", kind: "password", required: true },
        ],
      };
    if (service === "telegram" && flow === "phone")
      return { type: "user_input", fields: [{ id: "phone", label: "Номер телефона", kind: "phone", required: true }] };
    if (flow === "qr") return { type: "display_and_wait", kind: "qr", data: `most://login/${service}/demo` };
    return { type: "web_login", url: `https://example.org/oauth/${service}` };
  }

  function nextStep(service: ServiceKind, flow: string, input: LoginInput): LoginStep {
    if (service === "telegram" && flow === "phone" && !("code" in input) && "phone" in input)
      return { type: "user_input", fields: [{ id: "code", label: "Код из Telegram", kind: "code", required: true }] };
    return {
      type: "complete",
      account: acc(`a-new-${loginCounter}`, service, input.address ?? input.phone ?? "новый аккаунт", Date.now()),
    };
  }
}

function acc(id: string, service: ServiceKind, label: string, connected_at: number): ConnectedAccount {
  return { id, service, label, state: "CONNECTED", connected_at };
}
