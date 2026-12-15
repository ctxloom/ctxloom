/** @jsxImportSource @opentui/solid */
// ctxloom's opencode ask indicator, the TUI half. WRITTEN by ctxloom into this
// session's home (tui/ctxloom-asks.tsx, listed in the home's tui.json): do not
// edit.
//
// Every name below is opencode v1.18.4's own, from its tagged source:
// packages/opencode/specs/tui-plugins.md (config in `tui.json`, a module is
// `default export { id, tui }` and never `server`, `api.slots.register`,
// `api.ui.toast`, `api.lifecycle.onDispose`, slot `app_bottom`: "rendered in
// normal layout flow below the active route", so on the home and the session
// screen alike, and added to rather than replacing the host's footer) and
// packages/plugin/src/tui.ts (`TuiToast`: variant, title, message, duration).
import { createSignal } from "solid-js"
import type { TuiPlugin, TuiPluginModule } from "@opencode-ai/plugin/tui"
import { start } from "./ctxloom-asks.js"

const tui: TuiPlugin = async (api) => {
  const [count, setCount] = createSignal(0)
  const stop = start({
    show: setCount,
    toast: (message: string) => api.ui.toast({ variant: "warning", title: "ctxloom", message, duration: 8000 }),
  })
  api.lifecycle.onDispose(stop)
  api.slots.register({
    order: 100,
    slots: {
      app_bottom() {
        return count() > 0 ? (
          <box paddingLeft={2} flexShrink={0}>
            <text fg={api.theme.current.warning}>
              ⚠ {count()} permission {count() === 1 ? "ask" : "asks"} waiting: ctxloom deck
            </text>
          </box>
        ) : null
      },
    },
  })
}

const plugin: TuiPluginModule & { id: string } = {
  id: "ctxloom.asks",
  tui,
}

export default plugin
