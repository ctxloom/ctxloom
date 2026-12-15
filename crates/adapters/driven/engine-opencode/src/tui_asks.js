// ctxloom's opencode ask indicator, the logic half. WRITTEN by ctxloom into
// this session's home (tui/ctxloom-asks.js, imported by tui/ctxloom-asks.tsx):
// do not edit.
//
// It polls `<COMMAND> hook opencode execute asks`, which prints the count of
// permission asks waiting in the session's project (the reader the claude
// statusline uses), and tells the human once per change of that count: a
// toast, and the count for the footer. It imports node's builtins and nothing
// else, so it runs under node and Bun.

import { spawn } from "node:child_process"

const COMMAND = "ctxloom"
const ARGS = ["hook", "opencode", "execute", "asks"]
// The poll cadence: claude's statusline refreshInterval is the same 5 s.
export const POLL_MS = 5000
// How long one reading may run before it is killed (the hook asks the daemon
// for at most 2 s).
const READ_MS = 4000

// The hook's environment: the TUI's, without the HOME opencode runs under
// (the session's own), so ctxloom finds its home through CTXLOOM_DATA_DIR,
// and without the TUI's own server password.
function hookEnv() {
  const env = { ...process.env }
  delete env.HOME
  delete env.OPENCODE_SERVER_PASSWORD
  return env
}

// The count the hook prints; null when it cannot run, fails, is killed or
// prints anything but one whole number. Never rejects.
export function readCount() {
  return new Promise((resolve) => {
    let said = ""
    let over = false
    let timer
    const done = (value) => {
      if (over) return
      over = true
      clearTimeout(timer)
      resolve(value)
    }
    let child
    try {
      child = spawn(COMMAND, ARGS, { stdio: ["ignore", "pipe", "ignore"], env: hookEnv() })
    } catch {
      return done(null)
    }
    timer = setTimeout(() => {
      child.kill("SIGKILL")
      done(null)
    }, READ_MS)
    child.stdout.on("data", (chunk) => {
      said += chunk
    })
    child.on("error", () => done(null))
    child.on("close", (code) => done(code === 0 && /^\d+\s*$/.test(said) ? Number(said) : null))
  })
}

function told(count) {
  if (count === 0) return "No permission asks waiting"
  return `${count} permission ${count === 1 ? "ask" : "asks"} waiting: ctxloom deck`
}

// One reading per poll, the human told once per change. The count starts at
// 0, so a first reading of none says nothing; a failed reading changes
// nothing; a poll that starts while the last is still reading is skipped.
export function watcher({ read, toast, show }) {
  let last = 0
  let reading = false
  return {
    async poll() {
      if (reading) return
      reading = true
      try {
        const count = await read()
        if (count === null || count === undefined) return
        show(count)
        if (count !== last) {
          last = count
          toast(told(count))
        }
      } finally {
        reading = false
      }
    },
  }
}

// Poll now and every POLL_MS; returns the stop function.
export function start({ toast, show, read = readCount, every = POLL_MS }) {
  const w = watcher({ read, toast, show })
  w.poll()
  const timer = setInterval(() => w.poll(), every)
  return () => clearInterval(timer)
}
