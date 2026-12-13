import { Dynamic } from "solid-js/web";
import type { ServiceKind } from "../bindings/types";
import { SERVICES } from "../services";

/** Round monochrome badge with the service glyph (14 px by default). */
export function ServiceBadge(props: { service: ServiceKind; size?: number }) {
  const size = () => props.size ?? 14;
  return (
    <span
      class="service-badge"
      data-service={props.service}
      style={{ width: `${size()}px`, height: `${size()}px` }}
      aria-hidden="true"
    >
      <Dynamic component={SERVICES[props.service].icon} size={Math.round(size() * 0.64)} stroke-width={2.25} />
    </span>
  );
}
