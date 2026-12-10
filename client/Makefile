.PHONY: all wasm browser server check

all: wasm

wasm:
	CARGO_TARGET_DIR=../target cargo build --manifest-path wasm/Cargo.toml --target wasm32-unknown-unknown --release --locked
	wasm-bindgen --target web --out-dir generated --out-name marmot_browser ../target/wasm32-unknown-unknown/release/marmot_browser.wasm

browser: wasm
	bun build index.ts --target=browser --format=esm --outfile=generated/browser/marmot.js
	cp generated/marmot_browser_bg.wasm generated/browser/

server:
	cargo build --manifest-path ../Cargo.toml --features server --bin marmot-server --bin marmot-solve --locked

check: wasm server
	bun run typecheck
	bun test
