# ──────────────────────────────────────────────────────────────────────────────
# Rust Transaction Service — sonic-test-rust namespace
# Deploys the Rust indexer + API into the Django test clone namespace.
# ──────────────────────────────────────────────────────────────────────────────

NAMESPACE   := sonic-test-rust
IMAGE       ?= registry.digitalocean.com/palmera/safe-transaction-service-rust
TAG         := 0.7.0

.PHONY: help deploy-all configmap redis migrate app switch-ingress rollback-ingress status logs-api logs-worker restart-api restart-worker ship teardown

help:
	@echo "Usage:"
	@echo "  make deploy-all       — Full deploy (configmap + redis + migrate + app + switch ingress)"
	@echo "  make configmap        — Apply Rust configmap"
	@echo "  make redis            — Scale up existing Redis deployment"
	@echo "  make migrate          — Run database migrations (Job)"
	@echo "  make app              — Deploy Rust API + worker"
	@echo "  make switch-ingress   — Patch ingress to point to rust-api:8000"
	@echo "  make rollback-ingress — Revert ingress to Django web:8888"
	@echo "  make status           — Show pod/svc/ingress status"
	@echo "  make logs-api         — Tail API logs"
	@echo "  make logs-worker      — Tail worker logs"
	@echo "  make restart-api      — Rollout restart API"
	@echo "  make restart-worker   — Rollout restart worker"
	@echo "  make ship             — Build, push, and deploy using image SHA"
	@echo "  make teardown         — Scale down all Rust components"

# ── Configmap ──────────────────────────────────────────────────────────────────

configmap:
	kubectl apply -f env-configmap.yaml

# ── Redis (reuse existing Django redis, just scale up) ─────────────────────────

redis:
	kubectl scale deployment redis -n $(NAMESPACE) --replicas=1
	@echo "Waiting for Redis..."
	kubectl wait --for=condition=ready pod -l io.kompose.service=redis -n $(NAMESPACE) --timeout=60s

# ── Migrations ─────────────────────────────────────────────────────────────────

migrate: configmap
	kubectl delete job migrate-rust-tx-service -n $(NAMESPACE) --ignore-not-found
	kubectl apply -f migrate-job.yaml
	kubectl wait --for=condition=complete job/migrate-rust-tx-service -n $(NAMESPACE) --timeout=120s
	@echo "Migrations complete"

# ── Application ────────────────────────────────────────────────────────────────

app: configmap
	kubectl apply -f api-deployment.yaml
	kubectl apply -f api-service.yaml
	kubectl apply -f worker-headless-service.yaml
	kubectl apply -f worker-statefulset.yaml

# ── Full deploy ────────────────────────────────────────────────────────────────

deploy-all: configmap redis migrate app switch-ingress
	@echo "Deployed Rust TX service to $(NAMESPACE)"

# ── Ingress switch ─────────────────────────────────────────────────────────────

switch-ingress:
	kubectl patch ingress api-ingress -n $(NAMESPACE) --type=json \
		-p='[{"op":"replace","path":"/spec/rules/0/http/paths/0/backend","value":{"service":{"name":"rust-api","port":{"number":8000}}}}]'
	@echo "Ingress now points to rust-api:8000"

rollback-ingress:
	kubectl patch ingress api-ingress -n $(NAMESPACE) --type=json \
		-p='[{"op":"replace","path":"/spec/rules/0/http/paths/0/backend","value":{"service":{"name":"web","port":{"number":8888}}}}]'
	@echo "Ingress reverted to Django web:8888"

# ── Ship (build + push + deploy by SHA) ────────────────────────────────────────

ship:
	docker build --platform linux/amd64 -t $(IMAGE):$(TAG) -f ../../Dockerfile ../..
	docker push $(IMAGE):$(TAG)
	$(eval DIGEST := $(shell docker inspect --format='{{index .RepoDigests 0}}' $(IMAGE):$(TAG) 2>/dev/null || docker image inspect $(IMAGE):$(TAG) --format='{{index .RepoDigests 0}}'))
	@echo "Deploying image: $(DIGEST)"
	kubectl set image deployment/rust-api rust-api=$(DIGEST) -n $(NAMESPACE)
	kubectl set image statefulset/worker worker=$(DIGEST) -n $(NAMESPACE)
	@echo "Waiting for rollout..."
	kubectl rollout status deployment/rust-api -n $(NAMESPACE) --timeout=180s
	kubectl rollout status statefulset/worker -n $(NAMESPACE) --timeout=300s
	@echo "Ship complete: $(DIGEST)"

# ── Reprocess (equivalent to Django's manage.py process_txs_again) ─────────────

reprocess-all:
	@echo "Resetting ALL Safes for reprocessing..."
	kubectl exec -n $(NAMESPACE) pod/worker-0 -- worker --reprocess-safes
	@echo "Done. TxProcessor will rebuild SafeStatus on next cycle."

reprocess-safe:
	@test -n "$(SAFE)" || (echo "Usage: make reprocess-safe SAFE=0xABC..."; exit 1)
	kubectl exec -n $(NAMESPACE) pod/worker-0 -- worker --reprocess-safes --safe $(SAFE)

# ── Observability ──────────────────────────────────────────────────────────────

status:
	@echo "── Pods ──"
	@kubectl get pods -n $(NAMESPACE) -o wide
	@echo ""
	@echo "── Services ──"
	@kubectl get svc -n $(NAMESPACE)
	@echo ""
	@echo "── Ingress ──"
	@kubectl get ingress -n $(NAMESPACE)

logs-api:
	kubectl logs -n $(NAMESPACE) -l app=rust-api -f --tail=100

logs-worker:
	kubectl logs -n $(NAMESPACE) -l app=worker -f --tail=100

# ── Restart ────────────────────────────────────────────────────────────────────

restart-api:
	kubectl rollout restart deployment/rust-api -n $(NAMESPACE)

restart-worker:
	kubectl rollout restart statefulset/worker -n $(NAMESPACE)

# ── Teardown (scale down, don't delete namespace) ──────────────────────────────

teardown:
	kubectl scale deployment rust-api -n $(NAMESPACE) --replicas=0
	kubectl scale statefulset worker -n $(NAMESPACE) --replicas=0
	@echo "Rust components scaled down in $(NAMESPACE)"
