# QuillTrace skill installation

The Rust binary contains all six skills. Use a fresh host skills directory or one without other versions of these skills. Keep the binary on PATH. Installation is separate from any existing research workspace.

- Install with `quilltrace skills install <skills-root>`.
- Verify an existing installation with `quilltrace skills verify <skills-root>`.
- After installing a newer binary, explicitly run `quilltrace skills update <skills-root>`.
- Use `quilltrace skills rollback <skills-root>` to restore the previous set.
- Use `quilltrace skills uninstall <skills-root>` to move the files to a local backup.

Manual copies have no QuillTrace receipt. Leave them in place. A modified managed skill needs review before any update. Never grant permissions, update software or publish data as a side effect of research.
