# Third-Party Notices

The root [MIT License](LICENSE) applies to original Samp Engine source code and
project-authored files. It does **not** relicense third-party software, runtime
binaries, plugins, include files, or other bundled materials.

Third-party components retain the licenses and copyright notices supplied by
their respective authors. Inclusion in this repository is not a statement that
a component is MIT-licensed or that every form of redistribution is permitted.

## Components with license information present in this repository

### SynFTP

- Bundled component: `src-tauri/resources/plugins/SynFTP/SynFTP.dll`
- License document: `src-tauri/resources/plugins/SynFTP/license_SynFTP.txt`
- License identified in the included document: GNU General Public License, version 3.
- Upstream source reference included in `src-tauri/resources/plugins/SynFTP/source.txt`:
  https://github.com/Alexey-T/SynFTP

Review the complete GPL-3.0 text and the upstream project's corresponding-source
and redistribution requirements before distributing a build containing SynFTP.

## Components requiring separate rights/license verification

The current repository tree contains additional bundled files for which a
complete license/redistribution grant was not established by the notices found
during this repository audit. Examples include:

- SA-MP runtime files such as `samp-server.exe`, `samp-npc.exe`,
  `announce.exe`, and related DLLs under `src-tauri/resources/`.
- SA-MP include files. For example, `src-tauri/resources/include/a_samp.inc`
  contains a copyright notice for the SA-MP Team (2005–2012).
- Pawn/Pawno compiler binaries, tools, debug symbols, and include files under
  `src-tauri/resources/pawno/`.
- Bundled plugins and their DLL/SO binaries under
  `src-tauri/resources/plugins/`, other than components with an explicit
  license file noted above.
- Other third-party libraries or assets stored under `src-tauri/resources/`.

Do not interpret the root MIT license as permission to redistribute these
components. Verify the applicable upstream license and redistribution rights
for each component before publishing installers or portable archives that
contain them.

## Dependencies

Rust crates and npm packages are distributed under their own licenses. Refer to
the relevant package metadata and upstream license files; they are not relicensed
by the Samp Engine root license.
