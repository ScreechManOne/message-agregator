import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";
import type { ConnectedAccount, Conversation } from "../bindings/types";
import { ChannelSwitcher } from "../components/ChannelSwitcher";
import { Composer } from "../components/Composer";

const acc = (id: string, service: ConnectedAccount["service"], label: string): ConnectedAccount => ({
  id, service, label, state: "CONNECTED", connected_at: 0,
});
const telegram = acc("tg", "telegram", "@anna");
const mail = acc("mail", "email", "me@x.ru");
const conv: Conversation = {
  id: "c1", title: "Анна", service: "telegram", account: "tg", kind: "direct", last_activity: 0,
  unread_count: 0, pinned: false, is_request: false, folders: [],
};

describe("ChannelSwitcher", () => {
  it("lists channels and reports the picked one", () => {
    const onChange = vi.fn();
    render(() => <ChannelSwitcher options={[telegram, mail]} value="tg" onChange={onChange} />);
    fireEvent.click(screen.getByRole("button"));
    expect(screen.getAllByRole("option")).toHaveLength(2);
    fireEvent.click(screen.getByText(/Почта · me@x.ru/));
    expect(onChange).toHaveBeenCalledWith("mail");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("is inert with a single channel", () => {
    render(() => <ChannelSwitcher options={[telegram]} value="tg" onChange={() => {}} />);
    expect((screen.getByRole("button") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("Composer channel switch", () => {
  it("sends a text through the conversation account by default", () => {
    const onSend = vi.fn();
    render(() => <Composer conversation={conv} channels={[telegram, mail]} replyTo={null} onCancelReply={() => {}} onSend={onSend} />);
    fireEvent.input(screen.getByPlaceholderText("Написать сообщение…"), { target: { value: "привет" } });
    fireEvent.click(screen.getByLabelText("Отправить"));
    const msg = onSend.mock.calls[0]![0];
    expect(msg.body).toEqual({ type: "text", text: "привет" });
    expect(msg.via_account).toBeNull();
  });

  it("switching to mail adds a subject and sends an email via that account", () => {
    const onSend = vi.fn();
    render(() => <Composer conversation={conv} channels={[telegram, mail]} replyTo={null} onCancelReply={() => {}} onSend={onSend} />);
    expect(screen.queryByPlaceholderText("Тема")).toBeNull();
    fireEvent.click(screen.getByLabelText(/Канал отправки/));
    fireEvent.click(screen.getByText(/Почта · me@x.ru/));
    fireEvent.input(screen.getByPlaceholderText("Тема"), { target: { value: "Договор" } });
    fireEvent.input(screen.getByPlaceholderText("Написать сообщение…"), { target: { value: "Во вложении" } });
    fireEvent.click(screen.getByLabelText("Отправить"));
    const msg = onSend.mock.calls[0]![0];
    expect(msg.via_account).toBe("mail");
    expect(msg.body).toMatchObject({ type: "email", subject: "Договор", text: "Во вложении" });
  });

  it("does not send an empty message", () => {
    const onSend = vi.fn();
    render(() => <Composer conversation={conv} channels={[telegram]} replyTo={null} onCancelReply={() => {}} onSend={onSend} />);
    expect((screen.getByLabelText("Отправить") as HTMLButtonElement).disabled).toBe(true);
  });
});
