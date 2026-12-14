import type { Component } from "solid-js";
import {
  AtSign,
  Camera,
  Gamepad2,
  Globe,
  Hash,
  Mail,
  MessageCircle,
  Phone,
  Send,
  Users,
} from "lucide-solid";
import type { FlowId, ServiceKind } from "./bindings/types";
import type { Key } from "./i18n";

interface ServiceMeta {
  /** Monochrome glyph (Lucide); brand colors are never used. */
  icon: Component<{ size?: number; "stroke-width"?: number }>;
  /** Implemented in the MVP; other services are listed as "soon". */
  mvp: boolean;
  business: boolean;
  /** Login flows offered in the wizard (the core has no flow listing yet). */
  flows: { id: FlowId; name: Key }[];
}

const generic = { icon: Globe, mvp: false, business: false, flows: [] };

export const SERVICES: Record<ServiceKind, ServiceMeta> = {
  email: { icon: Mail, mvp: true, business: false, flows: [{ id: "app_password", name: "flow.password" }] },
  telegram: {
    icon: Send,
    mvp: true,
    business: false,
    flows: [
      { id: "qr", name: "flow.qr" },
      { id: "phone", name: "flow.phone" },
    ],
  },
  whatsapp: { icon: MessageCircle, mvp: true, business: false, flows: [{ id: "qr", name: "flow.qr" }] },
  discord: { icon: Gamepad2, mvp: true, business: false, flows: [{ id: "web", name: "flow.web" }] },
  slack: { icon: Hash, mvp: true, business: true, flows: [{ id: "web", name: "flow.web" }] },
  instagram: { ...generic, icon: Camera },
  vk: { ...generic, icon: AtSign },
  signal: generic,
  max: generic,
  google_messages: generic,
  matrix: generic,
  whatsapp_business: { ...generic, icon: Phone, business: true },
  meta_business: { ...generic, business: true },
  microsoft_teams: { ...generic, icon: Users, business: true },
  shared_inbox: { ...generic, icon: Mail, business: true },
  max_business: { ...generic, business: true },
};

export const serviceKey = (s: ServiceKind): Key => `svc.${s}`;
export const MVP_SERVICES = (Object.keys(SERVICES) as ServiceKind[]).filter((s) => SERVICES[s].mvp);
export const ALL_SERVICES = Object.keys(SERVICES) as ServiceKind[];
