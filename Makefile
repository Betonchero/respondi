.PHONY: check fmt lint test deny build ui ui-dev compliance compliance-ws compliance-mock docker docker-run docker-run-store

COMPLIANCE_DIR ?= compliance/openresponses
BASE_URL ?= http://127.0.0.1:8080/v1
API_KEY ?= test
MODEL ?= gpt-4o-mini
FILTER ?=
WS_TESTS = websocket-response,websocket-sequential-responses,websocket-continuation,websocket-reconnect-store-false-recovery,websocket-previous-response-not-found,websocket-failed-continuation-evicts-cache

check: fmt lint test deny

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

deny:
	cargo deny check

build: ui
	cargo build --release -p respondi-server --bin respondi

ui:
	cd ui && npm ci && npm run build

ui-dev:
	cd ui && npm install && npm run dev

compliance:
	cd $(COMPLIANCE_DIR) && bun run bin/compliance-test.ts \
		--base-url $(BASE_URL) \
		--api-key $(API_KEY) \
		--model $(MODEL) \
		$(if $(FILTER),--filter "$(FILTER)",)

compliance-ws:
	$(MAKE) compliance FILTER=$(if $(FILTER),$(FILTER),$(WS_TESTS))

compliance-mock:
	./scripts/compliance-mock.sh

docker:
	docker build -f docker/Dockerfile -t respondi:local .

docker-run:
	docker run --rm -p 127.0.0.1:8080:8080 \
		--read-only --cap-drop=ALL --security-opt no-new-privileges \
		-e RESPONDI_API_KEY="$${RESPONDI_API_KEY:?set RESPONDI_API_KEY}" \
		respondi:local

docker-run-store:
	docker run --rm -p 127.0.0.1:8080:8080 \
		--read-only --cap-drop=ALL --security-opt no-new-privileges \
		-e RESPONDI_API_KEY="$${RESPONDI_API_KEY:?set RESPONDI_API_KEY}" \
		-e RESPONDI_STORE_BACKEND=redb \
		-e RESPONDI_STORE_PATH=/data/respondi.db \
		-v respondi-data:/data \
		respondi:local
