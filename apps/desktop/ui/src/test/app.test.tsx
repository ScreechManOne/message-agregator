import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { beforeEach, describe, expect, it } from "vitest";
import App from "../App";
import { createMockCore } from "../core/mock";

describe("App with the mock core", () => {
  beforeEach(() => localStorage.setItem("most.onboarded", "1"));

  it("keeps message requests out of the inbox and shows them in «Запросы»", async () => {
    render(() => <App core={createMockCore()} />);
    await waitFor(() => expect(screen.getByText("Анна Смирнова")).toBeTruthy());
    expect(screen.queryByText("Неизвестный")).toBeNull();
    fireEvent.click(screen.getAllByLabelText("Запросы")[0]!);
    await waitFor(() => expect(screen.getByText("Неизвестный")).toBeTruthy());
    expect(screen.queryByText("Анна Смирнова")).toBeNull();
  });

  it("labels chats with the account when a service has several accounts", async () => {
    const { container } = render(() => <App core={createMockCore()} />);
    await waitFor(() => expect(screen.getByText("Анна Смирнова")).toBeTruthy());
    const labels = [...container.querySelectorAll(".account-label")].map((e) => e.textContent);
    expect(labels).toContain("t.sidorov@company.ru");
    expect(labels).not.toContain("+7 900 ··· 12 34"); // a single Telegram account needs no label
  });

  it("shows the analytics stub", async () => {
    render(() => <App core={createMockCore()} />);
    fireEvent.click(await screen.findByLabelText("Меню"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Аналитика" }));
    expect(await screen.findByText(/входит в план «Бизнес»/)).toBeTruthy();
  });

  it("opens a conversation and sends a message", async () => {
    render(() => <App core={createMockCore()} />);
    fireEvent.click(await screen.findByText("Анна Смирнова"));
    await screen.findByText("Привет! Скинешь договор?");
    fireEvent.input(screen.getByPlaceholderText("Написать сообщение…"), { target: { value: "Привет!" } });
    fireEvent.click(screen.getByLabelText("Отправить"));
    await waitFor(() => expect(screen.getAllByText("Привет!").length).toBeGreaterThan(0));
  });
});
