# Licensing

FLint is open source. Its two parts are under different licences:

| Part | Folder | Licence | Why |
|---|---|---|---|
| **Plugin** (`FLint.vst3`, `FLint.component`) | [`plugin/`](plugin/) | **GNU AGPL v3 or later** — [`plugin/LICENSE`](plugin/LICENSE) | It is built with [JUCE](https://juce.com), used under JUCE's AGPLv3 option, which requires the plugin to be AGPL as well. |
| **Daemon** (`flint-daemon`, all Rust crates) | [`daemon/`](daemon/) | **MIT** — [`daemon/LICENSE`](daemon/LICENSE) | It does not use JUCE. It is a separate program that the plugin talks to over a localhost HTTP API. |
| Legacy V1 prototype | [`sidecar/`](sidecar/) | ISC (see `sidecar/package.json`) | Node.js prototype, to be archived. |

What this means for you:

- **Using FLint** (making music with it) puts no obligations on you or your projects. Your `.flp` files, samples and stems are yours.
- **Redistributing or modifying the plugin:** you must release your version's full source code under the AGPL v3 (or later) to everyone you give it to.
- **Reusing the daemon code** (e.g. the `flint-flp` `.flp` parser): MIT, so keep the copyright notice and you're free to use it anywhere, including closed-source software.

Third-party components keep their own licences (Rust crates: mostly MIT / Apache-2.0; JUCE: AGPLv3 option; plugin SDKs: their vendors' terms). Release packages ship a `THIRD_PARTY_NOTICES` file listing them.
