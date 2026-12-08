# `network`: host ports a containerised agent may reach

A containerised agent (`runtime: container-rootless`) gets pasta, podman's
user-mode network. Through it the host's loopback is CLOSED: a model server that
listens only on `127.0.0.1` (ollama on `127.0.0.1:11434`) refuses the agent.

`network.host_ports` opens named ports of the host's loopback, and only those:

```yaml
agents:
  opencode-container:
    engine: { use: opencode }
    runtime: { use: container-rootless }
    network:
      host_ports: [11434]
```

- **Where it is read:** an agent binding (`agents.<name>.network`) or an engine
  block (`engines.<engine>.network`); the agent's wins. Home layers only: a
  project's own `network` is held back like its `env` and `command`, so a
  cloned repository cannot open the host's loopback to its own agents.
- **Default:** no key, no forward. Ports are whole numbers from 1 to 65535.
- **What it renders:** `--network pasta:-T,<port>,...`, one pasta forward per
  port (container namespace to the host's loopback). The spec always states
  its network (`--network pasta` with no ports), so a `containers.conf`
  `default_rootless_network_cmd = "slirp4netns"` does not change what a
  container reaches. Host networking is never produced.
- **Refused:** port 0, a port listed twice, and the port the daemon listens on
  (a child reaches the daemon only by the reach ctxloom gives it).
- **Engines:** rootless podman only. A docker or rootful podman container with
  `host_ports` is refused with `host-ports-need-rootless-podman`.
- **Platform:** pasta is Linux. macOS and Windows runs through a podman machine
  are not rendered yet and are unverified.
