# SSH tunnels

[Manual](README.md) · Deutsch: [SSH-Tunnel](../de/tunnels.md)

The tunnel manager forwards ports through a saved SSH session. Each tunnel uses its own SSH connection in the background. This page applies to Werkterm 1.8.

## Prerequisites

- A saved SSH session, see [Sessions](sessions.md).
- On Linux, ports below 1024 usually need root rights. Choose a port from 1024 up, for example 8181.

## Tunnel types

| Type | Effect |
| --- | --- |
| **Local -L** | Forwards a local port through SSH to the target |
| **Remote -R** | Forwards a port on the SSH server to a target on this computer |
| **Dynamic -D** | Provides a local SOCKS5 proxy; supports only connections without authentication |

## Create a tunnel

1. Open **Tools > SSH tunnels** and choose **New tunnel**.
2. Enter a **Name**, choose the **Type** and, under **Session**, the SSH session (**Choose SSH session**).
3. Enter listen address and port:
   - Local and dynamic: group **On this computer**. `127.0.0.1` means this computer only.
   - Remote: group **On the SSH server**. Port 0 lets the server assign one automatically.
4. For **Local** and **Remote**, enter the target (**Host**, **Port**). For **Local** it is seen from the SSH server (`localhost` = the SSH server itself), for **Remote** from this computer. Dynamic tunnels have no fixed target.
5. Optionally set **Start on launch** and **Reconnect automatically**.
6. Save. The preview in the dialog shows the route, for example `127.0.0.1:8080 → via "Webserver" → localhost:80`.

Example: Local, listen address `127.0.0.1`, port `8181`, target `localhost:80`, session on `server.example.com`. Afterwards `http://127.0.0.1:8181` points to the web server of the server.

Warning: a listen address that does not mean only this computer (for example `0.0.0.0`) makes the tunnel usable by other devices on the network. Werkterm requires explicit confirmation for this (**Expose and start**), also for the automatic start.

## Start and stop a tunnel

The table shows **Name**, **Type**, **Listens on**, **Target**, **Session**, **Status**, **Connections** and **Bytes ↑/↓**. The column **Actions** contains **Start**, **Stop**, **Edit** and delete.

- Status: **Stopped**, **Connecting…**, **Active**, **Reconnecting…**, **Error**.
- Stop the tunnel before editing it.
- Deleting stops the tunnel and asks first (**Confirm delete**).
- The footer shows **Tunnels: n active**.

A session that a tunnel uses cannot be deleted. With an unknown host key or missing credentials, Werkterm asks when the tunnel starts, also with **Start on launch**.

## Verification

- Status **Active** and a rising number under **Connections**.
- Example: open `http://127.0.0.1:8181` in the browser.
- Werkterm reports ports in use (**Port 8181 is already in use**). **Show open local ports** shows which process uses the port (see [Small tools](small-tools.md)).

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| Port is already in use | Choose another port. |
| Port usually needs root privileges on Linux | Choose a port from 1024 up. |
| Remote forwarding rejected | The port on the server is in use, or the server policy forbids forwarding. |
| Tunnel not started | Check session data, host key and authentication. |

## Rollback

**Stop** ends the forwarding. When quitting Werkterm and when switching the data folder, Werkterm stops running tunnels; quitting lists them first.

## Known limitations

- Tunnels with **Start on launch** open an SSH connection to the saved target when Werkterm starts, without a further click.
- Dynamic tunnels (SOCKS5) do not support authentication at the proxy.

Next: [Macros](macros.md)
