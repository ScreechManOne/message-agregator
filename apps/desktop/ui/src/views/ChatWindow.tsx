import { onMount } from "solid-js";
import { useStore } from "../store";
import { ChatView } from "./ChatView";

/** A single conversation in its own window (`#/chat/<id>`). */
export function ChatWindow(props: { conversation: string }) {
  const s = useStore();
  onMount(() => void s.select(props.conversation));
  return (
    <div class="quick">
      <ChatView narrow={false} standalone />
    </div>
  );
}
