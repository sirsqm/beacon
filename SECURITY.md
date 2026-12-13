# Security Policy

## Supported versions

Beacon is in early development. Security fixes are applied to the `main` branch
and to the latest published pre-release, when one exists. Older snapshots are not
supported.

## Reporting a vulnerability

Please **do not** open a public GitHub issue for a suspected vulnerability.

Report it privately through GitHub's
[private vulnerability reporting](https://github.com/sirsqm/beacon/security/advisories/new)
or by email to **sirsamyoudev@gmail.com**.

Include:

- a description of the issue and its impact,
- the affected version, commit, or platform,
- reproduction steps or a proof of concept,
- any suggested mitigation.

You can expect an initial acknowledgement within seven days. We will coordinate a
fix and disclosure timeline with you. Please allow reasonable time for a fix
before public disclosure.

## Scope

Relevant areas include:

- unsafe code or memory-safety issues (Beacon forbids `unsafe` in its own crates),
- project file parsing and path handling,
- command or MCP tool input validation,
- dependency vulnerabilities with a realistic exploit path,
- denial-of-service issues in media or project processing,
- privilege or sandbox boundary issues.

The current repository does not yet decode untrusted media or expose a network
server. Those surfaces will expand the scope as they are implemented.

## Dependency policy

Dependencies are reviewed for maintenance status, license compatibility, and
security history. Dependabot monitors Cargo and GitHub Actions dependencies.
Security-sensitive parsing code should use well-maintained libraries rather than
custom implementations.
