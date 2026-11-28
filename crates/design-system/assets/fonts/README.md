# Aurora typefaces

Database Studio embeds the two Aurora typefaces so the interface looks the same on every Mac,
whatever is installed locally.

| Family | Files | Source | Licence |
| --- | --- | --- | --- |
| Plus Jakarta Sans | Regular, Medium, SemiBold, Bold, ExtraBold | [tokotype/PlusJakartaSans](https://github.com/tokotype/PlusJakartaSans) `fonts/ttf` | SIL OFL 1.1 (`OFL-PlusJakartaSans.txt`) |
| IBM Plex Mono | Regular, Medium, SemiBold, Italic | [google/fonts](https://github.com/google/fonts) `ofl/ibmplexmono` | SIL OFL 1.1 (`OFL-IBMPlexMono.txt`) |

The files are unmodified, downloaded on 28/11/2026. Only static instances are shipped: GPUI picks
the nearest static weight, so the variable fonts are not used. "Plex" is a Reserved Font Name of
IBM Corp.; the font is embedded unchanged, so the name is kept.

`ds_design_system::fonts::register_fonts` loads them into the text system at start-up, and
`sync_gpui_component_theme` makes them the default UI and monospace families.
