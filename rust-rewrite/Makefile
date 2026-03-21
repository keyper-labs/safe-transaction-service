# ──────────────────────────────────────────────────────────────────────────────
# Rust Transaction Service — Development & Deployment
#
# Main workflow:
#   make ship       — build image, push, deploy to k8s by SHA digest
#   make parity     — run parity check against Django
#   make cycle      — ship + parity (deploy then verify)
# ──────────────────────────────────────────────────────────────────────────────

NAMESPACE     ?= sonic-rust
REGISTRY      ?= registry.digitalocean.com/palmera
IMAGE         ?= $(REGISTRY)/safe-tx-service-rust
TAG           ?= latest
PYTHON_URL    ?= https://prod.sonic.keypersafe.xyz
RUST_URL      ?= http://localhost:8001
PARITY_REPORT ?= /tmp/parity_report.json
CYCLE_LOG     ?= parity_cycles.log
BUGS_DOC      ?= docs/operations/BUGS_AND_FIXES.md

SAFE_ETH_RUST ?= $(HOME)/safe-eth-rust

.PHONY: help build push ship parity cycle status logs-api logs-worker test check vendor

help:
	@echo "Development:"
	@echo "  make test          — cargo test --workspace"
	@echo "  make check         — cargo check --workspace"
	@echo ""
	@echo "Build & Deploy:"
	@echo "  make build         — Docker build (linux/amd64)"
	@echo "  make push          — Docker push"
	@echo "  make ship          — Build + push + deploy to k8s by SHA digest"
	@echo ""
	@echo "Parity:"
	@echo "  make parity                    — Run parity check (API suite)"
	@echo "  make parity SUITE=api,filters  — Run specific suites"
	@echo "  make cycle                     — Ship + wait + parity check + log results"
	@echo ""
	@echo "Cluster:"
	@echo "  make status        — Pod/svc status"
	@echo "  make logs-api      — Tail API logs"
	@echo "  make logs-worker   — Tail worker logs"

# ── Development ──────────────────────────────────────────────────────────────

test:
	cargo test --workspace

check:
	cargo check --workspace

# ── Vendor external crates ──────────────────────────────────────────────────
# Docker COPY does not follow symlinks, so we materialise the vendor directory
# with real files before building the image.

vendor:
	@echo "═══ Vendoring safe-protocol from GitHub ═══"
	rm -rf vendor/safe-protocol
	mkdir -p vendor
	@if [ -d "$(SAFE_ETH_RUST)/crates/safe-protocol" ]; then \
		echo "  Using local safe-eth-rust at $(SAFE_ETH_RUST)"; \
		cp -R $(SAFE_ETH_RUST)/crates/safe-protocol vendor/safe-protocol; \
	else \
		echo "  Cloning from GitHub..."; \
		git clone --depth 1 --filter=blob:none --sparse \
			https://github.com/keyper-labs/safe-eth-rs.git /tmp/safe-eth-rs-vendor 2>/dev/null || true; \
		cd /tmp/safe-eth-rs-vendor && git sparse-checkout set crates/safe-protocol; \
		cp -R /tmp/safe-eth-rs-vendor/crates/safe-protocol vendor/safe-protocol; \
		rm -rf /tmp/safe-eth-rs-vendor; \
	fi

# ── Build & Deploy ───────────────────────────────────────────────────────────

build: vendor
	docker build --platform linux/amd64 -t $(IMAGE):$(TAG) -f Dockerfile .

push:
	docker push $(IMAGE):$(TAG)

ship: vendor
	@echo "═══ Building image ═══"
	docker build --platform linux/amd64 -t $(IMAGE):$(TAG) -f Dockerfile .
	@echo ""
	@echo "═══ Pushing image ═══"
	docker push $(IMAGE):$(TAG)
	@echo ""
	@echo "═══ Deploying to cluster ═══"
	$(eval DIGEST := $(shell docker inspect --format='{{index .RepoDigests 0}}' $(IMAGE):$(TAG)))
	@echo "Image: $(DIGEST)"
	kubectl set image statefulset/worker worker=$(DIGEST) -n $(NAMESPACE)
	kubectl set image deployment/api api=$(DIGEST) -n $(NAMESPACE)
	@echo ""
	@echo "═══ Waiting for rollout ═══"
	@kubectl rollout status deployment/api -n $(NAMESPACE) --timeout=180s & \
	 kubectl rollout status statefulset/worker -n $(NAMESPACE) --timeout=300s & \
	 wait
	@echo ""
	@echo "═══ Ship complete ═══"
	@kubectl get pods -n $(NAMESPACE) -o wide
	@# Persist the digest for the cycle target to pick up
	@echo "$(DIGEST)" > /tmp/.last_ship_digest

# ── Parity ───────────────────────────────────────────────────────────────────

SUITE ?= api

parity:
	@echo "═══ Parity check (suite=$(SUITE)) ═══"
	-python3 scripts/parity_agent.py \
		--python-url $(PYTHON_URL) \
		--rust-url $(RUST_URL) \
		--suite $(SUITE) \
		--json --save $(PARITY_REPORT) -v
	@echo ""
	@echo "Report saved to $(PARITY_REPORT)"
	@python3 -c "\
import json; \
d=json.load(open('$(PARITY_REPORT)')); \
s=d.get('summary',{}); \
print(f'Total: {s.get(\"total\",0)}  critical: {s.get(\"critical\",0)}  high: {s.get(\"high\",0)}  medium: {s.get(\"medium\",0)}')"

# ── Cycle: ship → wait → parity → log ───────────────────────────────────────
#
# Runs the full build-deploy-verify loop and appends the results to both
# the cycle log (parity_cycles.log) and the bug-fixes doc.

cycle: ship
	@echo ""
	@echo "═══ Waiting 60s for pods to stabilize ═══"
	@sleep 60
	@$(MAKE) parity
	@echo ""
	@echo "═══ Recording cycle results ═══"
	@python3 -c "\
import json, datetime, os; \
digest = open('/tmp/.last_ship_digest').read().strip() if os.path.exists('/tmp/.last_ship_digest') else 'unknown'; \
d = json.load(open('$(PARITY_REPORT)')); \
s = d.get('summary', {}); \
now = datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%d %H:%M UTC'); \
short_sha = digest.split('sha256:')[-1][:12] if 'sha256:' in digest else digest[-12:]; \
issues = d.get('issues', []); \
from collections import Counter; \
kinds = Counter(i['kind'] for i in issues); \
sevs = Counter(i['severity'] for i in issues); \
high_list = [i for i in issues if i['severity'] in ('CRITICAL','HIGH')]; \
\
# ── Append to cycle log ── \
line = f'{now}  sha:{short_sha}  total={s.get(\"total\",0)}  critical={s.get(\"critical\",0)}  high={s.get(\"high\",0)}  medium={s.get(\"medium\",0)}  low={s.get(\"low\",0)}'; \
with open('$(CYCLE_LOG)', 'a') as f: \
    f.write(line + '\n'); \
print(f'Logged to $(CYCLE_LOG): {line}'); \
\
# ── Append to bug-fixes doc ── \
with open('$(BUGS_DOC)', 'a') as f: \
    f.write(f'\n---\n\n## Parity Run — {now}\n\n'); \
    f.write(f'**Image:** \`{digest}\`\n'); \
    f.write(f'**SHA:** \`{short_sha}\`\n\n'); \
    f.write(f'| Metric | Count |\n|--------|-------|\n'); \
    f.write(f'| Total issues | {s.get(\"total\",0)} |\n'); \
    f.write(f'| Critical | {s.get(\"critical\",0)} |\n'); \
    f.write(f'| High | {s.get(\"high\",0)} |\n'); \
    f.write(f'| Medium | {s.get(\"medium\",0)} |\n'); \
    f.write(f'| Low | {s.get(\"low\",0)} |\n\n'); \
    f.write(f'**By kind:** '); \
    f.write(', '.join(f'{k}={v}' for k,v in kinds.most_common()) + '\n\n'); \
    if high_list: \
        f.write(f'**High/Critical issues ({len(high_list)}):**\n\n'); \
        for h in high_list[:10]: \
            f.write(f'- [{h[\"kind\"]}] \`{h[\"detail\"][:120]}\`\n'); \
        if len(high_list) > 10: \
            f.write(f'- ... and {len(high_list)-10} more\n'); \
        f.write('\n'); \
    else: \
        f.write('No high/critical issues.\n\n'); \
print(f'Appended parity summary to $(BUGS_DOC)'); \
"

# ── Cluster observability (delegates to k8s/Makefile) ────────────────────────

status:
	@$(MAKE) -C k8s status

logs-api:
	@$(MAKE) -C k8s logs-api

logs-worker:
	@$(MAKE) -C k8s logs-worker
