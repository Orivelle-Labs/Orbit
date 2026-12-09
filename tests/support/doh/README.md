# DoH TLS fixture

`server.mjs` is a loopback-only HTTPS peer for native DNS tests. Its `.test` names,
CA and server private key are public test fixtures, never production credentials.
Only test clients explicitly trust `ca.pem`; tests do not install a system CA or
change hosts, DNS, proxies or system configuration. The private CA signing key is
not needed or shipped. The server certificate covers `doh.orbit.test` and
`origin.orbit.test`; `wrong.orbit.test` deliberately fails hostname verification.

Native tests start the existing Node runtime and keep transient files under the
project's `.cache/trusted-doh/tests`. Certificate validity ends in December 2036.
