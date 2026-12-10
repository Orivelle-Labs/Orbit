import { once } from "node:events";
import { createServer } from "node:http";
import { connect } from "node:net";

// Route the production updater hostname to the controlled TLS peer without
// depending on OS DNS/hosts or changing the application's trusted DoH resolver.
export async function createUpdaterProxy(port, listenPort = 0) {
  if (!Number.isInteger(port) || port < 1 || port > 65535)
    throw new Error("A loopback TLS peer port is required.");
  if (!Number.isInteger(listenPort) || listenPort < 0 || listenPort > 65535)
    throw new Error("A valid loopback proxy port is required.");
  const sockets = new Set();
  const tunnels = [];
  const track = (socket) => {
    sockets.add(socket);
    socket.on("error", () => socket.destroy());
    socket.once("close", () => sockets.delete(socket));
  };
  const server = createServer((_request, response) => {
    response.writeHead(403, { Connection: "close" }).end();
  });
  server.on("connection", track);
  server.on("connect", (request, client, head) => {
    const allowed = request.url === "github.com:443";
    tunnels.push({ authority: request.url, allowed });
    if (!allowed) {
      client.end(
        "HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
      );
      return;
    }
    // Never resolve or connect to the requested authority. Only this local
    // fixture is reachable; TLS still verifies the original github.com name.
    const peer = connect({ host: "127.0.0.1", port });
    track(peer);
    peer.on("error", () => client.destroy());
    client.once("close", () => peer.destroy());
    peer.once("close", () => client.destroy());
    peer.once("connect", () => {
      client.write("HTTP/1.1 200 Connection Established\r\n\r\n");
      if (head.length) peer.write(head);
      client.pipe(peer);
      peer.pipe(client);
    });
  });
  server.listen(listenPort, "127.0.0.1");
  await once(server, "listening");
  let closing;
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    tunnels,
    close() {
      closing ??= new Promise((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()));
        for (const socket of sockets) socket.destroy();
      });
      return closing;
    },
  };
}
