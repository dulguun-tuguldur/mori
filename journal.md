# Journal

## 2026-09-25
Brainstormed mori with Doc: SSH-only launcher TUI for 100+ FreeIPA hosts. Pushed back on Shift/Ctrl+Enter (terminals can't reliably tell them from Enter); we settled on Enter opening a menu with connect preselected. Satisfying session: Doc's answers were decisive and the scope stayed tight. Spec committed.

## 2026-09-26 — IP first, and tags from names
Flipped `connect_target` to address → IP → FQDN. The interesting part was not the
three-line change but the seven integration tests that had baked "connect means
FQDN" into their expectations — a reminder that fixtures encode policy.
Then derived env/role/app tags for 80 of 89 vSphere VMs from names alone. Names are
a lossy tag store: "VIX2 Db New" sits behind prod-zeely-db, so the name says vix2 and
DNS says zeely. Flagged rather than guessed.

## 2026-10-09
Mr. D noticed hosts could only arrive by import or by hand-editing hosts.toml. Added
`a` (a five-field form) and `mori add [user@]host[:port]`. He took `a` for add and moved
address override to `p` — the cost of one-letter keybindings is that the good letters
are already spoken for. Hand-added hosts have no source, so display_name had to learn
to fall back to the address before the ULID; nobody wants to ssh into 01K4….

## 2026-12-01
Mr. D asked how Linux users install mori. No hand-rolled script: cargo-dist already
writes one, we had simply never asked for it. Turned on the shell installer and static
musl targets. Ran the suite in an OrbStack Debian box first — every red test was a
missing tool (zsh, jq), not a portability bug. /dev/tty and XDG paths held up.
