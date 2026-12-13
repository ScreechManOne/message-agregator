import { Show } from "solid-js";
import type { ServiceKind } from "../bindings/types";
import { initials } from "../format";
import { ServiceBadge } from "./ServiceBadge";

export function Avatar(props: { name: string; service?: ServiceKind; size?: number }) {
  const size = () => props.size ?? 44;
  return (
    <span class="avatar" style={{ width: `${size()}px`, height: `${size()}px`, "font-size": `${size() * 0.36}px` }}>
      {initials(props.name)}
      <Show when={props.service}>{(s) => (
        <span class="avatar-badge"><ServiceBadge service={s()} /></span>
      )}</Show>
    </span>
  );
}
