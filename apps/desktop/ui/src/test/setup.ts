import { cleanup } from "@solidjs/testing-library";
import { afterEach } from "vitest";

// Tests run in Russian, the default locale of the product.
localStorage.setItem("most.locale", "ru");

afterEach(() => cleanup());
