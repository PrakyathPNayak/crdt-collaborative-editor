# Security Policy

## Supported Versions

| Version | Supported          |
| ------- | ------------------ |
| 0.1.x   | :white_check_mark: |

## Reporting a Vulnerability

If you discover a security vulnerability in this project, please report it
responsibly:

1. **Do not** open a public issue for security vulnerabilities
2. Email the maintainers with a description of the vulnerability
3. Include steps to reproduce the issue
4. Allow reasonable time for a fix before public disclosure

## Security Considerations

### CRDT Consistency

The CRDT merge operations are designed to satisfy Strong Eventual Consistency
(SEC). Any bug that causes replicas to diverge after receiving the same set of
operations is considered a critical security issue.

### Server Authentication

The current authentication mechanism uses a shared secret for token generation.
This is intended for development only. Production deployments should use proper
authentication (JWT, OAuth, etc.).

### WebSocket Security

- The server does not currently implement rate limiting
- No message size limits are enforced
- TLS should be configured via a reverse proxy in production
