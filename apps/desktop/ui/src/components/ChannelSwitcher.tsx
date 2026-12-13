import { createSignal, For, Show } from "solid-js";
import { Check, ChevronDown } from "lucide-solid";
import type { AccountId, ConnectedAccount } from "../bindings/types";
import { t } from "../i18n";
import { serviceKey } from "../services";
import { ServiceBadge } from "./ServiceBadge";

/** Picks the account a reply goes out through (Telegram, mail, ...). */
export function ChannelSwitcher(props: {
  options: ConnectedAccount[];
  value: AccountId;
  onChange: (id: AccountId) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const current = () => props.options.find((a) => a.id === props.value) ?? props.options[0];
  return (
    <div class="channel-switcher">
      <Show when={current()}>
        {(cur) => (
          <button
            type="button"
            class="channel-btn"
            aria-haspopup="listbox"
            aria-expanded={open()}
            aria-label={`${t("composer.channel")}: ${t(serviceKey(cur().service))} ${cur().label}`}
            disabled={props.options.length < 2}
            onClick={() => setOpen(!open())}
          >
            <ServiceBadge service={cur().service} size={18} />
            <Show when={props.options.length > 1}><ChevronDown size={14} /></Show>
          </button>
        )}
      </Show>
      <Show when={open()}>
        <ul class="menu channel-menu" role="listbox" aria-label={t("composer.via")}>
          <For each={props.options}>
            {(a) => (
              <li role="option" aria-selected={a.id === props.value}>
                <button
                  type="button"
                  class="menu-item"
                  onClick={() => {
                    props.onChange(a.id);
                    setOpen(false);
                  }}
                >
                  <ServiceBadge service={a.service} />
                  <span class="grow">{t(serviceKey(a.service))} · {a.label}</span>
                  <Show when={a.id === props.value}><Check size={14} /></Show>
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}
