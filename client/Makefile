.PHONY: all wasm browser server check

all: wasm

wasm:
	CARGO_TARGET_DIR=../target cargo build --manifest-path wasm/Cargo.toml --target wasm32-unknown-unknown --release --locked
	wasm-bindgen --target web --out-dir generated --out-name marmot_browser ../target/wasm32-unknown-unknown/release/marmot_browser.wasm

browser: wasm catalog.ts
	bun build index.ts --target=browser --format=esm --outfile=generated/browser/marmot.js
	cp generated/marmot_browser_bg.wasm generated/browser/
	bun run tsc --declaration --emitDeclarationOnly --rootDir . --outDir generated/browser index.ts --target ES2022 --module ESNext --moduleResolution bundler --lib ES2022,DOM,DOM.Iterable --strict --skipLibCheck --types bun
	mv generated/browser/index.d.ts generated/browser/marmot.d.ts

server:
	cargo build --manifest-path ../Cargo.toml --features server --bin marmot-server --bin marmot-solve --locked

check: wasm server catalog.ts
	bun run typecheck
	bun test

catalog.ts: catalog-build.ts records.ts policy.ts lints.ts
	bun catalog-build.ts
