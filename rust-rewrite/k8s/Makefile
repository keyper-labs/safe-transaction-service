# ──────────────────────────────────────────────────────────────────────────────
# Rust Transaction Service — Kubernetes Deployment
# Namespace: sonic-rust (parallel to the Python sonic namespace)
#
# Components:  api + worker + redis  (PostgreSQL + RPC are external)
# ──────────────────────────────────────────────────────────────────────────────

NAMESPACE   := sonic-rust
IMAGE       := registry.digitalocean.com/palmera/safe-tx-service-rust
TAG         := latest

.PHONY: help create-ns deploy-all infra app migrate status logs-api logs-worker restart-api restart-worker build push teardown

help:
	@echo "Usage:"
	@echo "  make deploy-all      — Full deploy (namespace + redis + api + worker)"
	@echo "  make create-ns       — Create the sonic-rust namespace"
	@echo "  make infra           — Deploy Redis"
	@echo "  make app             — Deploy api + worker"
	@echo "  make migrate         — Run database migrations (Job)"
	@echo "  make status          — Show pod/svc/hpa status"
	@echo "  make logs-api        — Tail api logs"
	@echo "  make logs-worker     — Tail worker logs"
	@echo "  make restart-api     — Rollout restart api"
	@echo "  make restart-worker  — Rollout restart worker"
	@echo "  make build           — Docker build"
	@echo "  make push            — Docker push"
	@echo "  make teardown        — Delete the entire namespace (DESTRUCTIVE)"

# ── Build ────────────────────────────────────────────────────────────────────

build:
	cd .. && docker build -t $(IMAGE):$(TAG) -f Dockerfile .

push:
	docker push $(IMAGE):$(TAG)

# ── Namespace ────────────────────────────────────────────────────────────────

create-ns:
	kubectl apply -f namespace.yaml

# ── Infrastructure (Redis only) ──────────────────────────────────────────────

infra: create-ns
	kubectl apply -f env-configmap.yaml
	kubectl apply -f infra/redis/

# ── Application ──────────────────────────────────────────────────────────────

app: create-ns
	kubectl apply -f env-configmap.yaml
	kubectl apply -f api/
	kubectl apply -f worker/

# ── Full deploy ──────────────────────────────────────────────────────────────

deploy-all: infra app
	@echo "Deployed to namespace $(NAMESPACE): redis + api + worker"

# ── Migrations ───────────────────────────────────────────────────────────────

migrate: create-ns
	kubectl apply -f env-configmap.yaml
	kubectl delete job migrate-rust-tx-service -n $(NAMESPACE) --ignore-not-found
	kubectl apply -f migrations/migrate-job.yaml
	kubectl wait --for=condition=complete job/migrate-rust-tx-service -n $(NAMESPACE) --timeout=120s
	@echo "Migrations complete"

# ── Observability ────────────────────────────────────────────────────────────

status:
	@echo "── Pods ──"
	@kubectl get pods -n $(NAMESPACE) -o wide
	@echo ""
	@echo "── Services ──"
	@kubectl get svc -n $(NAMESPACE)
	@echo ""
	@echo "── HPAs ──"
	@kubectl get hpa -n $(NAMESPACE)

logs-api:
	kubectl logs -n $(NAMESPACE) -l app=api -f --tail=100

logs-worker:
	kubectl logs -n $(NAMESPACE) -l app=worker -f --tail=100

# ── Restart ──────────────────────────────────────────────────────────────────

restart-api:
	kubectl rollout restart deployment/api -n $(NAMESPACE)

restart-worker:
	kubectl rollout restart statefulset/worker -n $(NAMESPACE)

# ── Teardown ─────────────────────────────────────────────────────────────────

teardown:
	@echo "This will DELETE the entire $(NAMESPACE) namespace!"
	@read -p "Type 'yes' to confirm: " confirm && [ "$$confirm" = "yes" ] || exit 1
	kubectl delete namespace $(NAMESPACE)
