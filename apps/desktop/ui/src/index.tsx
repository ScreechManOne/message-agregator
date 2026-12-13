import { render } from "solid-js/web";
import App from "./App";
import "@design/tokens.css";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root element is missing");

render(() => <App />, root);
