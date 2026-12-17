.PHONY: server-alpine deploy deploy-docs check-docs

MUSL_TARGET := x86_64-unknown-linux-musl
SERVER := target/$(MUSL_TARGET)/release/marmot-server
BROWSER := client/generated/browser

server-alpine:
	cargo zigbuild --release --locked --target $(MUSL_TARGET) --no-default-features --features server --bin marmot-server

target/mcp/marmot-mcp: client/hosted.ts client/release.json
	mkdir -p target/mcp
	bun build --compile --target=bun-linux-x64-musl --no-compile-autoload-dotenv --no-compile-autoload-bunfig $< --outfile=$@

deploy: server-alpine target/mcp/marmot-mcp
	stat mnt/. >/dev/null
	findmnt --mountpoint mnt --types fuse.sshfs --noheadings >/dev/null
	$(MAKE) -C client browser
	$(MAKE) check-docs
	deploy/publish-static mnt/static $(BROWSER)/*.d.ts $(BROWSER)/marmot_browser_bg.wasm $(BROWSER)/marmot.js
	install -m 755 $(SERVER) mnt/bin/.marmot-server.new
	mv -f mnt/bin/.marmot-server.new mnt/bin/marmot-server
	install -m 755 target/mcp/marmot-mcp mnt/bin/.marmot-mcp.new
	mv -f mnt/bin/.marmot-mcp.new mnt/bin/marmot-mcp
	$(MAKE) deploy-docs

deploy-docs:
	stat mnt/. >/dev/null
	findmnt --mountpoint mnt --types fuse.sshfs --noheadings >/dev/null
	deploy/check-docs --publish

check-docs:
	deploy/check-docs
