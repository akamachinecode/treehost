# Security policy

Treehost starts and stops processes, runs a local HTTPS proxy and keeps a local certificate authority. Please report vulnerabilities **privately** through GitHub: *Security → Report a vulnerability* on this repository. Do not open public issues for security problems.

We aim to acknowledge reports within 72 hours and to publish a fix and an advisory as soon as possible. Before v1.0, only the latest version is supported.

What protects you today:

- The API and the proxy listen on loopback only. The API needs a token that only your user can read, and checks the `Host` and `Origin` of every request.
- The certificate authority is made on your computer and its key never leaves it. Its certificate is constrained to `localhost`, its subdomains and `127.0.0.0/8`, so it cannot vouch for any other site.
- Only `treehost trust` needs your password, and it asks through the system's own dialog or `sudo`.
