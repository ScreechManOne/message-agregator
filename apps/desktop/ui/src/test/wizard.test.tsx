import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";
import type { ConnectedAccount, LoginStep } from "../bindings/types";
import { createMockCore } from "../core/mock";
import { LoginStepView, Wizard } from "../components/Wizard";

const account: ConnectedAccount = { id: "a1", service: "telegram", label: "+7 900", state: "CONNECTED", connected_at: 0 };

describe("LoginStepView draws every LoginStep type", () => {
  it("user_input: renders typed fields and submits values", () => {
    const onSubmit = vi.fn();
    const step: LoginStep = {
      type: "user_input",
      fields: [
        { id: "address", label: "Адрес", kind: "email", required: true },
        { id: "password", label: "Пароль", kind: "password", required: true },
        { id: "phone", label: "Телефон", kind: "phone", required: false },
      ],
    };
    const { container } = render(() => <LoginStepView step={step} onSubmit={onSubmit} />);
    expect(container.querySelector('input[name="address"]')?.getAttribute("type")).toBe("email");
    expect(container.querySelector('input[name="password"]')?.getAttribute("type")).toBe("password");
    expect(container.querySelector('input[name="phone"]')?.getAttribute("type")).toBe("tel");
    const submit = screen.getByRole("button") as HTMLButtonElement;
    expect(submit.disabled).toBe(true);
    fireEvent.input(container.querySelector('input[name="address"]')!, { target: { value: "a@b.ru" } });
    fireEvent.input(container.querySelector('input[name="password"]')!, { target: { value: "secret" } });
    expect(submit.disabled).toBe(false);
    fireEvent.submit(container.querySelector("form")!);
    expect(onSubmit).toHaveBeenCalledWith({ address: "a@b.ru", password: "secret" });
  });

  it("web_login: opens the page and continues on demand", () => {
    const onSubmit = vi.fn();
    const onOpenUrl = vi.fn();
    render(() => <LoginStepView step={{ type: "web_login", url: "https://x.test/login" }} onSubmit={onSubmit} onOpenUrl={onOpenUrl} />);
    fireEvent.click(screen.getByText("Открыть страницу входа"));
    expect(onOpenUrl).toHaveBeenCalledWith("https://x.test/login");
    fireEvent.click(screen.getByText("Я вошёл"));
    expect(onSubmit).toHaveBeenCalledWith({});
  });

  it("display_and_wait: shows a QR code", async () => {
    const { container } = render(() => (
      <LoginStepView step={{ type: "display_and_wait", kind: "qr", data: "most://login" }} pollMs={0} onSubmit={() => {}} />
    ));
    await waitFor(() => expect(container.querySelector(".qr svg")).not.toBeNull());
  });

  it("display_and_wait: shows a code and polls for the next step", () => {
    vi.useFakeTimers();
    const onSubmit = vi.fn();
    render(() => <LoginStepView step={{ type: "display_and_wait", kind: "code", data: "ABCD-1234" }} pollMs={1000} onSubmit={onSubmit} />);
    expect(screen.getByText("ABCD-1234")).toBeTruthy();
    vi.advanceTimersByTime(2100);
    expect(onSubmit).toHaveBeenCalledTimes(2);
    vi.useRealTimers();
  });

  it("complete: confirms the new account", () => {
    const onDone = vi.fn();
    render(() => <LoginStepView step={{ type: "complete", account }} onSubmit={() => {}} onDone={onDone} />);
    expect(screen.getByText("+7 900")).toBeTruthy();
    fireEvent.click(screen.getByText("Готово"));
    expect(onDone).toHaveBeenCalledWith(account);
  });
});

describe("Wizard", () => {
  it("connects an email account through the mock core", async () => {
    const core = createMockCore();
    const onConnected = vi.fn();
    const { container } = render(() => <Wizard core={core} onClose={() => {}} onConnected={onConnected} pollMs={0} />);
    fireEvent.click(container.querySelector('[data-service="email"]')!);
    await waitFor(() => expect(container.querySelector('[data-step="user_input"]')).not.toBeNull());
    fireEvent.input(container.querySelector('input[name="address"]')!, { target: { value: "new@mail.ru" } });
    fireEvent.input(container.querySelector('input[name="app_password"]')!, { target: { value: "pw" } });
    fireEvent.submit(container.querySelector("form")!);
    await waitFor(() => expect(container.querySelector('[data-step="complete"]')).not.toBeNull());
    fireEvent.click(screen.getByText("Готово"));
    expect(onConnected).toHaveBeenCalledTimes(1);
    expect((await core.listAccounts()).some((a) => a.label === "new@mail.ru")).toBe(true);
  });

  it("offers a choice of flows for Telegram", async () => {
    const core = createMockCore();
    const { container } = render(() => <Wizard core={core} onClose={() => {}} onConnected={() => {}} pollMs={0} />);
    fireEvent.click(container.querySelector('[data-service="telegram"]')!);
    expect(screen.getByText("QR-код")).toBeTruthy();
    fireEvent.click(screen.getByText("Номер телефона"));
    await waitFor(() => expect(container.querySelector('input[name="phone"]')).not.toBeNull());
  });

  it("disables services that are not in the MVP", () => {
    const { container } = render(() => <Wizard core={createMockCore()} onClose={() => {}} onConnected={() => {}} />);
    expect((container.querySelector('[data-service="signal"]') as HTMLButtonElement).disabled).toBe(true);
  });
});
