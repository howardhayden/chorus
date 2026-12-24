# Third-party notices

Third-party packages and tools retain their own copyright and license terms.
`package-lock.json` records the JavaScript dependency graph, registry
integrity values and package-reported license metadata. Historical dependency
inventories and audit records are retained under `evidence/releases/` and
`evidence/runs/`.

The browser simulation uses Serde, serde_json and wasm-bindgen. `Cargo.lock`
pins the Rust dependencies and their registry checksums. The
[WebAssembly dependency notices](public/wasm-notices.txt) list the packages
used to build the browser module and reproduce their license and notice files.
The deployed site serves the same text at `/wasm-notices.txt`.

Production code directly depends on Next.js, React, and React DOM. Build, test,
lint, documentation, and Cloudflare deployment tools are development
dependencies and remain part of the build and distribution review boundary.
No proprietary notice in this repository overrides a dependency's own terms.

The standard license texts under `LICENSES/` include historical Owner grants.
They are retained as evidence of prior scope and do not replace third-party
package notices or create a new grant over later Owner-controlled material.
