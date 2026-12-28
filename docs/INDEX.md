# tg-rs documentation

[Install and run](../README.md) · [Work queue](BACKLOG.md) · [Release gates](MVP.md)

## Product

| Question | Start here |
| --- | --- |
| How does tg-rs compare with Telegram Desktop? | [Feature parity and gaps](FEATURE_PARITY.md) |
| What works and how was it tested? | [Implemented features](FEATURES.md) · [Test runs and owner reports](PROGRESS.md) |
| What comes next? | [Roadmap](ROADMAP.md) · [Owner priorities](BACKLOG.md) · [Ideas](IDEAS.md) |
| What blocks a release? | [Release criteria](MVP.md) · [Audit findings](AUDIT.md) · [Resolutions and ignored tests](STATUS.md) |

## Development

- **Client:** [Architecture](ARCHITECTURE.md) · [Request classes](decisions/REQUEST_CLASSES.md) · [Decisions](decisions/DECISIONS.md) · [ADRs](adr/README.md)
- **Interface:** [Design](DESIGN.md) · [Source credits](../PORTING.md) · [Port notes](research/PORTING-details.md) · [Icons](../assets/icons-td/NOTICE.md)
- **Resources:** [Memory measurements](MEMORY.md) · [Disk policy](STORAGE.md)
- **TDLib:** [Calls in use](tdlib-cookbook.md) · [Pinned version and patches](TDLIB_RS_VENDOR.md) · [Library workspace](lib/README.md) · [Vendor notes](../vendor/README.md)
- **Upstream research:** [Architecture comparison](research/ARCHITECTURE_REFERENCE.md) · [Desktop notes](research/tdesktop-notes.md)

[Contributor rules](../AGENTS.md) · Crate maps: [layout](../crates/layout-core/AGENTS.md), [transport](../crates/td-core/AGENTS.md), [application](../crates/tg-app/AGENTS.md), [UI](../crates/tg-ui/AGENTS.md), [legacy backend](../crates/tg-core/AGENTS.md).

## Archive

[Historical reports and checklists](history/README.md) describe earlier builds.
Use the [journal](PROGRESS.md) for current verification evidence.
