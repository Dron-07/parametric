import React from "react";
import { createRoot } from "react-dom/client";
import { StoreProvider } from "./state/store";
import App from "./App";
import "@fontsource-variable/aspekta";
import "@fontsource-variable/jetbrains-mono";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/ui.css";
import "./styles/highlight.css";
import "./App.css";
createRoot(document.getElementById("root")!).render(<React.StrictMode><StoreProvider><App/></StoreProvider></React.StrictMode>);

