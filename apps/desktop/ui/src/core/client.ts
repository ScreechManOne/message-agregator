// Typed client over the core commands. The interface mirrors `CoreApi` (most-core),
// so a Tauri-backed implementation and the in-browser mock are interchangeable.
import type {
  AccountId,
  ConnectedAccount,
  Contact,
  Conversation,
  ConversationAction,
  ConversationFilter,
  ConversationId,
  CoreEvent,
  ExportFormat,
  ExportResult,
  FlowId,
  Folder,
  LoginId,
  LoginSession,
  MediaFile,
  MediaId,
  MediaVariant,
  LoginStep,
  Message,
  MessageId,
  OutgoingMessage,
  SearchHit,
  SearchQuery,
  ServerLogin,
  ServiceKind,
  ServiceOffer,
  SessionInfo,
  TimelinePage,
} from "../bindings/types";
import type { CatalogItem, InstalledTheme } from "../bindings/commands";

/** Answer to a `user_input` login step: field id to value (`LoginInput` in Rust). */
export type LoginInput = Record<string, string>;

/** Community themes (Tauri shell commands, see `most-themes`). */
export interface ThemeClient {
  listInstalled(): Promise<InstalledTheme[]>;
  /** Reads the community list with manifests and previews. */
  browse(): Promise<CatalogItem[]>;
  /** Installs or updates a theme by its registry id. */
  install(id: string): Promise<InstalledTheme>;
  uninstall(id: string): Promise<void>;
  /** Checked CSS of an installed theme. */
  css(id: string): Promise<string>;
  /** Links a theme folder the author is working on. */
  linkLocal(path: string): Promise<InstalledTheme>;
}

export interface CoreClient {
  themes: ThemeClient;
  /** Server address of this build. It is never shown to the user; empty when the build has none. */
  defaultServerUrl(): Promise<string>;
  /** The saved session, `null` when the login screen has to be shown. */
  currentSession(): Promise<SessionInfo | null>;
  loginServer(login: ServerLogin): Promise<SessionInfo>;
  /** Creates an account on the server and logs in. */
  registerServer(login: ServerLogin): Promise<SessionInfo>;
  logoutServer(): Promise<void>;
  /** Messengers of the server with their login flows. */
  listServices(): Promise<ServiceOffer[]>;
  /** Pins, archives or snoozes a chat, accepts or declines a request. `null` when it is gone. */
  updateConversation(conversation: ConversationId, action: ConversationAction): Promise<Conversation | null>;
  listConversations(filter: ConversationFilter): Promise<Conversation[]>;
  getTimeline(
    conversation: ConversationId,
    before: MessageId | null,
    limit: number,
  ): Promise<TimelinePage>;
  sendMessage(conversation: ConversationId, message: OutgoingMessage): Promise<Message>;
  react(
    conversation: ConversationId,
    message: MessageId,
    emoji: string,
    present: boolean,
  ): Promise<void>;
  markRead(conversation: ConversationId, upTo: MessageId): Promise<void>;
  search(query: SearchQuery): Promise<SearchHit[]>;
  listAccounts(): Promise<ConnectedAccount[]>;
  startConnect(service: ServiceKind, flow: FlowId): Promise<LoginSession>;
  submitLoginStep(login: LoginId, input: LoginInput): Promise<LoginStep>;
  disconnectAccount(account: AccountId): Promise<void>;
  listContacts(): Promise<Contact[]>;
  listFolders(): Promise<Folder[]>;
  exportChat(
    conversation: ConversationId,
    format: ExportFormat,
    path: string,
  ): Promise<ExportResult>;
  /** A media file on disk (downloaded and decrypted on first use). */
  getMedia(media: MediaId, variant: MediaVariant, mime: string): Promise<MediaFile>;
  /** Saves a media file to the Downloads folder and returns its path. Only the Tauri shell can. */
  saveMedia?(media: MediaId, mime: string, fileName: string): Promise<string>;
  /** Opens the conversation in its own window. Only the Tauri shell has windows. */
  openChatWindow?(conversation: ConversationId, title: string): Promise<void>;
  /** Opens the quick-reply mini window. Only the Tauri shell has windows. */
  openQuickReply?(): Promise<void>;
  /** Subscribes to core events. Returns the unsubscribe function. */
  subscribe(handler: (event: CoreEvent) => void): () => void;
}

export const emptyFilter: ConversationFilter = { unread_only: false };
