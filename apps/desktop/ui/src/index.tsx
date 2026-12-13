import { render } from "solid-js/web";
import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import App from "./App";
import { locale } from "./i18n";
import "@design/tokens.css";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root element is missing");

document.documentElement.lang = locale();
render(() => <App />, root);
