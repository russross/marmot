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
	install -m 755 $(SERVER) mnt/bin/.marmot-server.new
	mv -f mnt/bin/.marmot-server.new mnt/bin/marmot-server
	install -m 644 $(BROWSER)/*.d.ts $(BROWSER)/marmot_browser_bg.wasm mnt/static/
	install -m 644 $(BROWSER)/marmot.js mnt/static/
	install -m 755 target/mcp/marmot-mcp mnt/bin/.marmot-mcp.new
	mv -f mnt/bin/.marmot-mcp.new mnt/bin/marmot-mcp
	$(MAKE) deploy-docs

deploy-docs:
	stat mnt/. >/dev/null
	findmnt --mountpoint mnt --types fuse.sshfs --noheadings >/dev/null
	install -m 644 deploy/README.md mnt/llm/index.md
	sed 's|\[index.ts\](../client/index.ts)|[marmot.d.ts](../static/marmot.d.ts)|' spec/api.md > mnt/llm/api.md
	install -d -m 755 mnt/llm/marmot/references
	install -D -m 644 deploy/skills/marmot/SKILL.md mnt/llm/marmot/SKILL.md
	install -D -m 644 deploy/skills/marmot-local/SKILL.md mnt/llm/marmot-local/SKILL.md
	install -D -m 644 deploy/skills/marmot-mcp/SKILL.md mnt/llm/marmot-mcp/SKILL.md
	install -m 644 deploy/skills/marmot/references/*.md mnt/llm/marmot/references/
	install -m 644 deploy/changes.md client/release.json mnt/llm/

check-docs:
	deploy/check-docs
