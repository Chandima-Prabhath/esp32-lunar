# Documentation index

This directory contains current engineering guidance. Start here rather than relying on old audit notes or issue-specific snapshots.

## Current reference documents

| Document | Purpose |
|---|---|
| [Architecture](ARCHITECTURE.md) | Current repository and firmware architecture |
| [OTA architecture](OTA_ARCHITECTURE.md) | Current signed update flow, transport and recovery |
| [OTA security](OTA_SECURITY.md) | Explicit trust boundaries and security decisions |
| [OTA release operations](OTA_RELEASES.md) | Development package and manual OTA release procedure |
| [ESP32 OTA validation](ESP32_OTA_VALIDATION.md) | Automated coverage, hardware evidence and qualification gaps |
| [CI](CI.md) | Workflow triggers, checks and artifact behavior |
| [Production readiness](PRODUCTION_READINESS.md) | Product release gate checklist |
| [Technical debt](TECH_DEBT.md) | Prioritized current engineering gaps |

Repository-wide rules are in [POLICIES.md](../POLICIES.md).

## Historical records

`audits/` contains dated audit reports and the remediation plan produced on 2026-12-27. They are retained as historical evidence and are not authoritative descriptions of the current implementation. Use [TECH_DEBT.md](TECH_DEBT.md) for current status and acceptance criteria.

## Documentation maintenance

- Current-state documents must describe the code and workflow on the branch they target.
- Record observed hardware results with their date and distinguish them from emulator/host tests.
- Do not describe a proposed feature as implemented.
- Do not promote a security preference into a requirement unless it is in the agreed project policy.
- When a document is superseded, update links and either remove it or clearly mark it as historical.
