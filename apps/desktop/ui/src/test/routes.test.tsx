import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import App from "../App";
import { createMockCore } from "../core/mock";
import { parseRoute } from "../route";

describe("parseRoute", () => {
  it("knows the windows opened by the shell", () => {
    expect(parseRoute("")).toEqual({ kind: "main" });
    expect(parseRoute("#/quick")).toEqual({ kind: "quick" });
    expect(parseRoute("#/chat/c-anna-tg")).toEqual({ kind: "chat", conversation: "c-anna-tg" });
  });
  it("decodes the percent-encoded conversation id", () => {
    expect(parseRoute("#/chat/%21a%20b%3Ax%2Fy%23z")).toEqual({ kind: "chat", conversation: "!a b:x/y#z" });
  });
  it("falls back to the main window on garbage", () => {
    expect(parseRoute("#/chat/%E0%A4%A")).toEqual({ kind: "main" });
    expect(parseRoute("#/nope")).toEqual({ kind: "main" });
  });
});

describe("own windows", () => {
  beforeEach(() => localStorage.setItem("most.onboarded", "1"));
  afterEach(() => { window.location.hash = ""; });

  it("#/chat/<id> shows one chat without the three-column shell", async () => {
    window.location.hash = "#/chat/c-anna-tg";
    const { container } = render(() => <App core={createMockCore()} />);
    await screen.findByText("Привет! Скинешь договор?");
    expect(container.querySelector(".rail")).toBeNull();
    expect(container.querySelector(".profile")).toBeNull();
    expect(screen.getByPlaceholderText("Написать сообщение…")).toBeTruthy();
  });

  it("#/quick lists unread chats, opens one and goes back", async () => {
    window.location.hash = "#/quick";
    const { container } = render(() => <App core={createMockCore()} />);
    await screen.findByText("Мама");
    expect(container.querySelector(".rail")).toBeNull();
    expect(screen.queryByText("Макс")).toBeNull(); // read chats are not listed
    expect(screen.queryByText("Неизвестный")).toBeNull(); // requests are not listed
    fireEvent.click(screen.getByText("Мама"));
    await screen.findByText("Позвони вечером, когда освободишься.");
    expect(screen.getByPlaceholderText("Написать сообщение…")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Назад"));
    await waitFor(() => expect(screen.queryByPlaceholderText("Написать сообщение…")).toBeNull());
  });
});
