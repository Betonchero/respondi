.PHONY: check fmt lint test deny build compliance compliance-mock docker docker-run

COMPLIANCE_DIR ?= ../openresponses
BASE_URL ?= http://127.0.0.1:8080/v1
API_KEY ?= test
MODEL ?= gpt-4o-mini
FILTER ?=

check: fmt lint test deny

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

deny:
	cargo deny check

build:
	cargo build --release -p respondi-server --bin respondi

compliance:
	cd $(COMPLIANCE_DIR) && bun run bin/compliance-test.ts \
		--base-url $(BASE_URL) \
		--api-key $(API_KEY) \
		--model $(MODEL) \
		$(if $(FILTER),--filter "$(FILTER)",)

compliance-mock:
	./scripts/compliance-mock.sh

docker:
	docker build -f docker/Dockerfile -t respondi:local .

docker-run:
	docker run --rm -p 127.0.0.1:8080:8080 \
		--read-only --cap-drop=ALL --security-opt no-new-privileges \
		respondi:local
