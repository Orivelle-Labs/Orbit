import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { request } from "node:http";
import { createServer } from "node:https";
import test from "node:test";
import { connect as connectTls } from "node:tls";
import {
  createPanelProxy,
  createUpdaterProxy,
} from "../windows/updater-proxy.mjs";

const fixture = new URL("../support/doh/", import.meta.url);
const key = await readFile(new URL("server-key.pem", fixture));
const cert = await readFile(new URL("server.pem", fixture));
const ca = await readFile(new URL("ca.pem", fixture));

async function peer(t, proxyPort, createProxy = createUpdaterProxy) {
  const requests = [];
  const server = createServer({ key, cert }, (request, response) => {
    requests.push({
      path: request.url,
      host: request.headers.host,
      sni: request.socket.servername,
    });
    response.end("controlled updater response");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const proxy = await createProxy(server.address().port, proxyPort);
  t.after(async () => {
    await proxy.close();
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  });
  return { proxy, requests };
}

function tunnel(proxy, authority = "github.com:443", head = "") {
  return new Promise((resolve, reject) => {
    const url = new URL(proxy.url);
    const connection = request({
      hostname: url.hostname,
      port: url.port,
      method: "CONNECT",
      path: authority,
      agent: false,
    });
    connection.once("error", reject);
    connection.setTimeout(3_000, () =>
      connection.destroy(new Error("timeout")),
    );
    connection.once("connect", (response, socket, buffered) => {
      resolve({ status: response.statusCode, socket, buffered });
    });
    connection.end(head);
  });
}

test("updater CONNECT reaches only the local TLS peer and preserves HTTPS", async (t) => {
  const { proxy, requests } = await peer(t);
  assert.equal(new URL(proxy.url).hostname, "127.0.0.1");
  const reply = await tunnel(proxy);
  assert.equal(reply.status, 200);
  const socket = connectTls({
    socket: reply.socket,
    servername: "origin.orbit.test",
    ca,
  });
  await once(socket, "secureConnect");
  assert.equal(socket.authorized, true);
  const chunks = [];
  socket.on("data", (chunk) => chunks.push(chunk));
  const ended = once(socket, "end");
  socket.write(
    "GET /latest.json HTTP/1.1\r\nHost: origin.orbit.test\r\nConnection: close\r\n\r\n",
  );
  await ended;
  assert.match(Buffer.concat(chunks).toString(), /controlled updater response/);
  assert.deepEqual(requests, [
    {
      path: "/latest.json",
      host: "origin.orbit.test",
      sni: "origin.orbit.test",
    },
  ]);
  assert.deepEqual(proxy.tunnels, [
    { authority: "github.com:443", allowed: true },
  ]);
});

test("the desktop and updater fixtures cannot forward to each other's origins", async (t) => {
  const { proxy, requests } = await peer(t, undefined, createPanelProxy);
  const updater = await peer(t);
  const panel = "orivelle.powerbyte.io:443";
  for (const [target, authority] of [
    [updater.proxy, panel],
    [proxy, "github.com:443"],
    [proxy, "api.github.com:443"],
    [updater.proxy, "api.github.com.evil.test:443"],
    [proxy, "orivelle.powerbyte.io:80"],
    [proxy, "orivelle.powerbyte.io.test:443"],
  ]) {
    const reply = await tunnel(target, authority);
    assert.equal(reply.status, 403);
    reply.socket.destroy();
  }
  const reply = await tunnel(proxy, panel);
  assert.equal(reply.status, 200);
  const socket = connectTls({
    socket: reply.socket,
    servername: "origin.orbit.test",
    ca,
  });
  await once(socket, "secureConnect");
  assert.equal(socket.authorized, true);
  const ended = once(socket, "end");
  socket.resume();
  socket.write(
    "GET /healthz HTTP/1.1\r\nHost: origin.orbit.test\r\nConnection: close\r\n\r\n",
  );
  await ended;
  assert.deepEqual(requests, [
    { path: "/healthz", host: "origin.orbit.test", sni: "origin.orbit.test" },
  ]);
  assert.deepEqual(updater.requests, []);
});

test("the updater API tunnel is restricted to the loopback peer", async (t) => {
  const { proxy } = await peer(t);
  const reply = await tunnel(proxy, "api.github.com:443");
  assert.equal(reply.status, 200);
  reply.socket.destroy();
});

test("updater proxy rejects other hosts, ports and ordinary HTTP requests", async (t) => {
  const { proxy, requests } = await peer(t);
  for (const authority of [
    "example.com:443",
    "github.com:80",
    "github.com.evil.test:443",
    "127.0.0.1:443",
    "github.com:443@evil.test:443",
  ]) {
    const reply = await tunnel(proxy, authority);
    assert.equal(reply.status, 403);
    reply.socket.destroy();
  }
  const status = await new Promise((resolve, reject) => {
    const connection = request(proxy.url, (response) => {
      response.resume();
      resolve(response.statusCode);
    });
    connection.once("error", reject);
    connection.end();
  });
  assert.equal(status, 403);
  assert.equal(requests.length, 0);
  assert.equal(proxy.tunnels.length, 5);
  assert(proxy.tunnels.every((attempt) => !attempt.allowed));
});

test("updater tunnel retains TLS issuer and hostname rejection", async (t) => {
  const { proxy, requests } = await peer(t);
  for (const options of [
    { servername: "origin.orbit.test", ca: [] },
    { servername: "wrong.orbit.test", ca },
  ]) {
    const reply = await tunnel(proxy);
    assert.equal(reply.status, 200);
    const socket = connectTls({ socket: reply.socket, ...options });
    await assert.rejects(once(socket, "secureConnect"), /certificate|verify/i);
    socket.destroy();
  }
  assert.equal(requests.length, 0);
});

test("closing the updater proxy tears down stalled tunnels and is repeatable", async (t) => {
  const { proxy } = await peer(t);
  const reply = await tunnel(proxy);
  assert.equal(reply.status, 200);
  const closed = once(reply.socket, "close");
  await proxy.close();
  await closed;
  await proxy.close();
});

test("a reserved proxy port remains stable across application launches", async (t) => {
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const port = reservation.address().port;
  await new Promise((resolve) => reservation.close(resolve));
  const { proxy } = await peer(t, port);
  assert.equal(new URL(proxy.url).port, String(port));
  const reply = await tunnel(proxy);
  assert.equal(reply.status, 200);
  reply.socket.destroy();
});
