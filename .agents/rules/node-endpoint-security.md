# Node Endpoint & SSRF Security

Enforces strict FQDN validation, centralized daemon URL construction, and redirect suppression for all panel-to-daemon requests.

## When this applies

- Modifying `StoreNodeRequest`, `UpdateNodeRequest`, `Node`, `ValidNodeFqdn`, or any service/controller calling `skyportd` endpoints.
- Constructing outbound HTTP or WebSocket URLs from `Node::$fqdn` or `Node::$daemon_port`.

## Rules

- **CRITICAL**: NEVER interpolate `$node->fqdn` directly into `sprintf('%s://%s:%d/...')` or string URL templates; ALWAYS use `$node->daemonUrl($path)` (or `websocket: true`), which re-validates `ValidNodeFqdn::isValid()` and asserts `parse_url()` invariants (fail closed).
- **CRITICAL**: ALWAYS validate `fqdn` in node Form Requests (`StoreNodeRequest`, `UpdateNodeRequest`) with `ValidNodeFqdn` (`max:253`), rejecting URL delimiters (`:`, `/`, `?`, `#`, `@`, whitespace), link-local/IMDS IPs (`169.254.0.0/16`, `0.0.0.0/8`), cloud metadata hostnames, and numeric/hex/octal IPv4 shorthands.
- **ALWAYS** chain `->withoutRedirecting()` on every outbound daemon `Http` request so a malicious or compromised endpoint cannot pivot into SSRF or leak `Authorization` bearer tokens via 3xx redirects.
- **NEVER** reflect arbitrary upstream `Content-Type` headers on proxied daemon downloads (`downloadInstallLog`); pin safe MIME types and set `X-Content-Type-Options: nosniff`.
- **ALWAYS** cover URL injection, IMDS SSRF, redirect suppression, and poisoned-DB regressions in `tests/Feature/NodeFqdnSecurityTest.php`.
