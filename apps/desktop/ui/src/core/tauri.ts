// Core client backed by Tauri commands (snake_case, same names as `CoreApi` methods).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { CoreEvent } from "../bindings/types";
import type { CoreClient } from "./client";

export function createTauriCore(): CoreClient {
  return {
    loginServer: (login) => invoke("login_server", { login }),
    listConversations: (filter) => invoke("list_conversations", { filter }),
    getTimeline: (conversation, before, limit) =>
      invoke("get_timeline", { conversation, before, limit }),
    sendMessage: (conversation, message) => invoke("send_message", { conversation, message }),
    react: (conversation, message, emoji, present) =>
      invoke("react", { conversation, message, emoji, present }),
    markRead: (conversation, upTo) => invoke("mark_read", { conversation, upTo }),
    search: (query) => invoke("search", { query }),
    listAccounts: () => invoke("list_accounts"),
    startConnect: (service, flow) => invoke("start_connect", { service, flow }),
    submitLoginStep: (login, input) => invoke("submit_login_step", { login, input }),
    disconnectAccount: (account) => invoke("disconnect_account", { account }),
    listContacts: () => invoke("list_contacts"),
    listFolders: () => invoke("list_folders"),
    exportChat: (conversation, format, path) =>
      invoke("export_chat", { conversation, format, path }),
    subscribe(handler) {
      const pending = listen<CoreEvent>("core-event", (e) => handler(e.payload));
      return () => void pending.then((off) => off());
    },
  };
}
