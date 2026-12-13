// Controlled TLS peer for native DNS tests. Uses synthetic names and test-only keys.
import https from "node:https";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const directory = fileURLToPath(new URL(".", import.meta.url));
const [root, mode] = process.argv.slice(2);
const log = path.join(root, "requests.jsonl");
function record(value) {
  fs.appendFileSync(log, `${JSON.stringify(value)}\n`);
}
function encoded(name) {
  return Buffer.concat([
    ...name
      .split(".")
      .map((label) =>
        Buffer.concat([Buffer.from([label.length]), Buffer.from(label)]),
      ),
    Buffer.from([0]),
  ]);
}
function recordBytes(owner, kind, ttl, data) {
  const header = Buffer.alloc(10);
  header.writeUInt16BE(kind, 0);
  header.writeUInt16BE(1, 2);
  header.writeUInt32BE(ttl, 4);
  header.writeUInt16BE(data.length, 8);
  return Buffer.concat([owner, header, data]);
}
const server = https.createServer(
  {
    key: fs.readFileSync(path.join(directory, "server-key.pem")),
    cert: fs.readFileSync(path.join(directory, "server.pem")),
  },
  (request, response) => {
    const chunks = [];
    let size = 0;
    request.on("data", (chunk) => {
      size += chunk.length;
      if (size > 65535) request.destroy();
      else chunks.push(chunk);
    });
    request.on("end", () => {
      if (request.url !== "/dns-query") {
        record({
          path: request.url,
          method: request.method,
          host: request.headers.host,
        });
        response.writeHead(200, { "Content-Type": "application/json" });
        response.end(JSON.stringify({ ok: true }));
        return;
      }
      const query = Buffer.concat(chunks);
      if (
        request.method !== "POST" ||
        request.headers["content-type"] !== "application/dns-message" ||
        request.headers.accept !== "application/dns-message" ||
        query.length < 17
      ) {
        response.writeHead(400).end();
        return;
      }
      let offset = 12;
      const labels = [];
      while (query[offset]) {
        const length = query[offset++];
        labels.push(query.subarray(offset, offset + length).toString());
        offset += length;
      }
      const host = labels.join(".");
      const kind = query.readUInt16BE(offset + 1);
      record({ path: request.url, kind, host, sni: request.socket.servername });
      if (mode === "http-fail" || (mode === "v6-fail" && kind === 28)) {
        response.writeHead(503).end();
        return;
      }
      if (mode === "redirect") {
        response
          .writeHead(302, {
            Location: `https://doh.orbit.test:${server.address().port}/trap`,
          })
          .end();
        return;
      }
      if (mode === "content-type") {
        response
          .writeHead(200, { "Content-Type": "application/json" })
          .end("{}");
        return;
      }
      const header = Buffer.from(query.subarray(0, 12));
      header.writeUInt16BE(
        mode === "servfail" ? 0x8182 : mode === "negative" ? 0x8183 : 0x8180,
        2,
      );
      const ttl = mode === "zero-ttl" ? 0 : mode === "aged" ? 10 : 60;
      const answer = [];
      if (mode === "negative") {
        header.writeUInt16BE(1, 8);
        const fields = Buffer.alloc(20);
        [1, 30, 30, 60, 20].forEach((value, index) =>
          fields.writeUInt32BE(value, index * 4),
        );
        answer.push(
          recordBytes(
            Buffer.from([0xc0, 12]),
            6,
            60,
            Buffer.concat([
              encoded("ns.orbit.test"),
              encoded("admin.orbit.test"),
              fields,
            ]),
          ),
        );
      } else if (mode !== "servfail") {
        header.writeUInt16BE(1, 6);
        const ipv4 = host === "localhost" ? [203, 0, 113, 77] : [127, 0, 0, 1];
        const ipv6 =
          host === "localhost"
            ? Buffer.from("20010db8000000000000000000000077", "hex")
            : Buffer.from("00000000000000000000000000000001", "hex");
        answer.push(
          recordBytes(
            Buffer.from([0xc0, 12]),
            kind,
            ttl,
            kind === 1 ? Buffer.from(ipv4) : ipv6,
          ),
        );
      }
      response.setHeader("Content-Type", "application/dns-message");
      if (mode === "aged") response.setHeader("Age", "10");
      if (mode === "oversize") {
        response.writeHead(200);
        response.write(Buffer.alloc(32768));
        response.end(Buffer.alloc(32768));
      } else if (
        mode === "slow" ||
        mode === "delayed" ||
        (mode === "v4-delayed" && kind === 1) ||
        (mode === "v6-slow" && kind === 28)
      ) {
        setTimeout(
          () =>
            response.end(
              Buffer.concat([header, query.subarray(12), ...answer]),
            ),
          mode === "delayed" || mode === "v4-delayed" ? 150 : 4000,
        );
      } else {
        response.end(Buffer.concat([header, query.subarray(12), ...answer]));
      }
    });
  },
);
server.on("tlsClientError", () => {});
server.listen(0, "127.0.0.1", () =>
  process.stdout.write(`${server.address().port}\n`),
);
