# Safe Transaction Service — Admin Panel UI Specification

## Context

Internal operations panel for the Rust blockchain indexer. Used by infrastructure operators to monitor indexing health, manage contract ABIs, flag tokens, and trigger reindex operations. Typically accessed during incidents or routine maintenance — clarity and speed matter more than visual impression.

## Tech Stack

| Layer | Choice |
|-------|--------|
| Framework | React 19 + TypeScript |
| Build | Vite |
| Styling | Tailwind CSS 4 |
| Components | shadcn/ui (themed to Palmera) |
| Data fetching | TanStack Query v5 |
| Routing | React Router v7 |
| Forms | React Hook Form + zod |
| Hosting | Separate deployment (Vercel / K8s static pod) |
| Auth | `X-Admin-Key` header, key stored in `localStorage` |

No Framer Motion. All motion is CSS `transition` only.

---

## Design System

### Colors

Palmera brand palette, adapted for utility density. No glow effects, no backdrop blur, no gradient text in the admin panel — those belong on the marketing site.

```css
:root {
  --background:     #0A0A0A;
  --surface:        #141414;
  --surface-alt:    #1E1E1E;
  --primary:        #85D8D4;
  --text:           #FFFFFF;
  --text-secondary: #A3A3A3;
  --danger:         #FF4444;
  --warning:        #F59E0B;
  --success:        #22C55E;
}
```

Borders use `border-primary/10` (subtle) and `border-primary/20` (interactive). No `border-primary/50` glow borders.

### Typography

| Role | Family | Size |
|------|--------|------|
| Headings | Ubuntu | `text-lg` bold |
| Body | Ubuntu | `text-sm` regular |
| Labels | Ubuntu | `text-xs` medium, uppercase, `text-text-secondary` |
| Code (addresses, hashes, blocks, JSON) | JetBrains Mono | `text-sm` |

Page titles are plain `text-lg font-bold text-white`. No gradient text.

### Buttons

| Type | Style | When |
|------|-------|------|
| Primary | `bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold` | Main actions: Save, Add, Confirm |
| Secondary | `bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm` | Cancel, filters, secondary actions |
| Destructive | `bg-danger/10 text-danger border border-danger/20 rounded-lg px-4 py-2 text-sm` | Delete, reprocess |

`rounded-lg` for all buttons. No `rounded-full` pills in the admin panel.

### Tables

```
bg-surface rounded-lg border border-primary/10
th: bg-surface-alt text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left
td: px-4 py-3 text-sm border-t border-primary/10
tr:hover: bg-primary/5
```

No card hover glow. No shadow on tables.

### Cards

Only used for dashboard stats. Simple:
```
bg-surface border border-primary/10 rounded-lg p-4
```

No hover effects on info-display cards. Hover effects only on interactive elements.

### Motion

| What | How | Duration |
|------|-----|----------|
| Button hover | `transition-colors` | 150ms |
| Row hover | `transition-colors` | 100ms |
| Dialog open/close | CSS `opacity` + `scale(0.98)` | 200ms |
| Toast appear | CSS slide-in from top | 200ms |

No entry animations. No staggered reveals. Content appears instantly.

---

## Pages & Layout

### Shell

```
+-----------------------------------------------------------+
| [Palmera logo]  Safe TX Admin     Chain 146    [lock icon] |
+------+----------------------------------------------------+
|      |                                                    |
| Dash |  [page content]                                   |
| Con  |                                                    |
| Tok  |                                                    |
| Jobs |                                                    |
| ---- |                                                    |
| Sys  |                                                    |
|      |                                                    |
+------+----------------------------------------------------+
```

- **Sidebar** (200px): `bg-surface-alt`, compact nav. Active: `text-primary bg-primary/5 border-l-2 border-primary`. Inactive: `text-text-secondary hover:text-white`.
- **Header** (48px): `bg-surface border-b border-primary/10`. Palmera logo (small), "Safe TX Admin" text, chain badge `bg-primary/10 text-primary text-xs rounded px-2 py-0.5`, lock icon to logout.
- **Content**: `bg-background p-6 max-w-6xl`

No footer. Sync status lives in the dashboard, not a persistent bar.

### Keyboard Shortcuts

| Shortcut | Action |
|----------|--------|
| `Cmd+K` / `Ctrl+K` | Open command palette (quick navigation) |
| `Esc` | Close dialog / command palette |
| `Ctrl+Enter` | Submit form |

---

### Page 1: Dashboard (`/`)

**Purpose:** Answer "is the indexer healthy?" in under 3 seconds.

```
+-----------------------------------------------------+
|  Dashboard                                           |
+-----------------------------------------------------+
|                                                      |
|  +------------------------------------------------+ |
|  |  [green dot] All systems operational            | |
|  |  Synced to block 65,500,100 . 6,604 Safes      | |
|  +------------------------------------------------+ |
|                                                      |
|  Indexers                                            |
|  +----------------+----------+--------+            |
|  | SafeEvents     | 65.5M    | Synced |            |
|  | ERC20          | 65.5M    | Synced |            |
|  | MasterCopies   | 65.5M    | Synced |            |
|  +----------------+----------+--------+            |
|                                                      |
|  Database                                            |
|  Safes: 6,604  Txs: 207,427  Tokens: 3,052         |
|  Contracts: 5  ABIs: 3                              |
|                                                      |
|  RPC                                                 |
|  rpc.soniclabs.com  Block: 65.5M  Syncing: no      |
|                                                      |
+-----------------------------------------------------+
```

**Status banner** is the first thing you see:
- **Green**: "All systems operational" — all indexers synced, RPC responding
- **Yellow**: "Indexing behind" — any indexer > 100 blocks behind chain head
- **Red**: "Indexer stalled" — any indexer > 10,000 blocks behind, or RPC unreachable

When yellow/red, the banner expands to show which indexer is behind and by how many blocks.

**Refresh**: Auto-poll every 15 seconds.

**States:**
- **Loading**: Skeleton placeholders for status banner and tables
- **Error (API unreachable)**: Red banner "Cannot reach API at {url}. Check connection." with retry button
- **Error (403)**: Redirect to login

---

### Page 2: Contracts (`/contracts`)

Two tabs: **Contracts** and **ABIs**.

#### Contracts Tab

```
+-----------------------------------------------------+
|  Contracts                          [+ Add Contract] |
+-----------------------------------------------------+
|  [Contracts] [ABIs]                                  |
|                                                      |
|  [Search...]  [Trusted: All v]                       |
|                                                      |
|  +----------+------------------+-----+-------+-----+ |
|  | Address  | Name             | ABI | Trust | ... | |
|  +----------+------------------+-----+-------+-----+ |
|  | 0x9641.. | MultiSendCallOnly|  *  |   *   | E D | |
|  | 0x40A2.. | MultiSendCallOnly|  *  |   *   | E D | |
|  | 0x3886.. | MultiSend        |  *  |   *   | E D | |
|  +----------+------------------+-----+-------+-----+ |
|                                                      |
|  3 contracts                                         |
+-----------------------------------------------------+
```

- Addresses: `font-mono text-sm`, click to copy (toast: "Copied")
- ABI/Trust: Small teal dot if yes, gray dash if no
- Actions: icon buttons, no labels. Edit pencil, delete trash.
- Delete: confirmation dialog — "Delete contract 0x9641...? This cannot be undone." [Cancel] [Delete]

**Empty state**: "No contracts registered. Add one to enable transaction decoding." [+ Add Contract]

**Loading state**: Table skeleton (5 rows)

#### Add/Edit Contract Dialog

```
+-------------------------------------------+
|  Add Contract                        [x]  |
+-------------------------------------------+
|                                           |
|  ADDRESS *                                |
|  [0x__________________________________ ]  |
|                                           |
|  NAME *                                   |
|  [__________________________________ ]    |
|                                           |
|  DISPLAY NAME                             |
|  [__________________________________ ]    |
|                                           |
|  ABI                                      |
|  [Select ABI...             v]            |
|                                           |
|  [x] Trusted for delegate call            |
|                                           |
|          [Cancel]  [Save]                 |
+-------------------------------------------+
```

Validation: address must match `/^0x[a-fA-F0-9]{40}$/`. Name required. Inline error below field in red.

#### ABIs Tab

Same table pattern. ABI editor uses a plain `<textarea>` with `font-mono` for JSON input. No syntax highlighting library — keep deps minimal.

---

### Page 3: Tokens (`/tokens`)

```
+-----------------------------------------------------+
|  Tokens (3,052)                    [+ Add Token]     |
+-----------------------------------------------------+
|                                                      |
|  [Search name/symbol... ]  [Trusted v]  [Spam v]    |
|                                                      |
|  [x] Select all                                      |
|  +--+----------+------+------+---+-----+----+       |
|  |[]| Address  | Name |Symbol|Dec|Trust|Spam|       |
|  +--+----------+------+------+---+-----+----+       |
|  |[]| 0x2921.. | USDC | USDC | 6 |  *  |    |       |
|  |[]| 0x039e.. | wS   | wS   |18 |  *  |    |       |
|  |[]| 0x50c4.. | WETH | WETH |18 |     |    |       |
|  |[]| 0xdead.. | SCAM | SCAM |18 |     | !! |       |
|  +--+----------+------+------+---+-----+----+       |
|                                                      |
|  Selected: 2   [Mark Trusted]  [Mark Spam]           |
|                                                      |
|  < 1 2 3 ... 153 >   20 per page                    |
+-----------------------------------------------------+
```

**Key changes from original:**
- **Checkbox column** for bulk selection
- **Bulk actions bar** appears when 1+ tokens selected: "Mark Trusted", "Mark Spam", "Clear Flags"
- **Server-side search** with 300ms debounce (not client-side filtering)
- **Inline flag toggle**: Click the dot in Trust/Spam column to toggle directly (no dialog). Shows loading spinner briefly.
- **Add Token button**: Opens dialog with fields: Address (mono, required), Name (required), Symbol (required), Decimals (default 18), Logo URI (optional), Trusted checkbox. Calls `POST /api/v1/admin/tokens`. Upserts on conflict.
- **Search by address**: Search box also matches token addresses (partial hex match).

**Empty state**: "No tokens found matching your filters." [Clear filters]

**Loading**: Table skeleton with shimmer

---

### Page 4: Jobs (`/jobs`)

```
+-----------------------------------------------------+
|  Jobs                                                |
+-----------------------------------------------------+
|                                                      |
|  Indexing Status        [auto-refresh: 10s]          |
|  +----------------+-----------+--------+-----------+ |
|  | Indexer         | Block     | Status | Behind    | |
|  +----------------+-----------+--------+-----------+ |
|  | SafeEvents     | 65,500,000| Synced |         0 | |
|  | ERC20          | 65,500,000| Synced |         0 | |
|  | MasterCopies   | 65,500,000| Synced |         0 | |
|  +----------------+-----------+--------+-----------+ |
|                                                      |
|  ── Reindex ──────────────────────────────────────── |
|                                                      |
|  SafeEvents from block: [________]  [Reindex]        |
|  ERC20 from block:      [________]  [Reindex]        |
|                                                      |
|  ── Danger Zone ──────────────────────────────────── |
|                                                      |
|  Reprocess SafeStatus                                |
|  Deletes all SafeStatus rows and rebuilds from       |
|  decoded transactions. Takes 30-60 minutes.          |
|                                                      |
|  ( ) All Safes                                       |
|  ( ) Specific addresses:                             |
|      [0x____________________________________ ]       |
|                                                      |
|  [!! Reprocess SafeStatus]                           |
|                                                      |
|  ── Recent Operations ────────────────────────────── |
|  14:23  Reindex SafeEvents from block 0 -> OK       |
|  14:20  Reprocess all Safes -> OK                    |
|                                                      |
+-----------------------------------------------------+
```

**Visual escalation:**
- **Reindex buttons**: Standard secondary style. Recoverable operation.
- **Reprocess button**: `bg-danger/10 text-danger border border-danger/20`. Has its own "Danger Zone" section with `border-l-4 border-danger` left accent.
- **Reprocess confirmation**: Two-step. First click shows dialog: "This will delete all SafeStatus rows. Type REPROCESS to confirm." Input field must match exactly. [Cancel] [Confirm]

**Behind column**: Number colored — `text-success` if 0, `text-warning` if 1-100, `text-danger` if >100.

**Recent operations**: Stored in `localStorage`. Max 20 entries. Shows timestamp, operation description, result (OK/Error). Errors show in `text-danger`.

---

### Page 5: System Info (`/system`)

Renamed from "Settings" — this is read-only system information plus the API connection config.

```
+-----------------------------------------------------+
|  System Info                                         |
+-----------------------------------------------------+
|                                                      |
|  API Connection                                      |
|  URL:  [https://prod.sonic-test-rust.keypersafe.xyz] |
|  Key:  [............]  [Show] [Test]                 |
|                                                      |
|  Service                                             |
|  Name: Safe Transaction Indexer (Rust)               |
|  Version: 0.6.1                                      |
|  L2 Network: true                                    |
|  Reorg Blocks: 200                                   |
|                                                      |
|  Master Copies                                       |
|  +----------+---------+--------+--------+            |
|  | Address  | Version | L2     | Block  |            |
|  +----------+---------+--------+--------+            |
|  | 0x3E5c.. | 1.3.0+L2|  true  | 65.5M |            |
|  | 0x29fc.. | 1.4.1+L2|  true  | 65.5M |            |
|  +----------+---------+--------+--------+            |
|                                                      |
|  Deployments                                         |
|  1.3.0: Safe, SafeL2                                 |
|  1.4.1: Safe, SafeL2                                 |
|  Factories: ProxyFactory x2                          |
|                                                      |
+-----------------------------------------------------+
```

**"Test" button**: Calls `GET /api/v1/about/` and shows green checkmark or red X with error message.

---

## Auth Flow

1. No key in `localStorage` -> show login page
2. Login page: single input "Admin API Key", [Connect] button
3. On submit: call `GET /api/v1/admin/diagnostics` with the key
4. **Success (200)**: Store key, redirect to dashboard
5. **Failure (403)**: Show inline error "Invalid API key" below the input. Input gets `border-danger` ring. No redirect, no page reload.
6. **Failure (network)**: Show "Cannot reach API. Check the URL." with a URL input field that defaults to `VITE_API_URL`.
7. Any subsequent 403 from any endpoint: Clear key, redirect to login with toast "Session expired"
8. Lock icon in header: Click to logout (clear key, redirect to login)

---

## API Client

```typescript
const API_BASE = import.meta.env.VITE_API_URL || '';

class ApiError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

async function adminFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const key = localStorage.getItem('admin_api_key');
  const res = await fetch(`${API_BASE}${path}`, {
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...(key ? { 'X-Admin-Key': key } : {}),
      ...options?.headers,
    },
  });

  if (res.status === 403) {
    localStorage.removeItem('admin_api_key');
    window.location.href = '/login';
    throw new ApiError(403, 'Unauthorized');
  }

  if (!res.ok) {
    const body = await res.text();
    throw new ApiError(res.status, body);
  }

  if (res.status === 204) return undefined as T;
  return res.json();
}
```

---

## Project Structure

```
admin-panel/
├── src/
│   ├── api/
│   │   ├── client.ts
│   │   ├── contracts.ts
│   │   ├── tokens.ts
│   │   ├── jobs.ts
│   │   └── diagnostics.ts
│   ├── components/
│   │   ├── layout/
│   │   │   ├── Sidebar.tsx
│   │   │   ├── Header.tsx
│   │   │   ├── Shell.tsx
│   │   │   └── CommandPalette.tsx
│   │   ├── contracts/
│   │   │   ├── ContractTable.tsx
│   │   │   ├── ContractDialog.tsx
│   │   │   ├── AbiTable.tsx
│   │   │   └── AbiDialog.tsx
│   │   ├── tokens/
│   │   │   ├── TokenTable.tsx
│   │   │   ├── TokenBulkActions.tsx
│   │   │   └── TokenFlagToggle.tsx
│   │   ├── jobs/
│   │   │   ├── IndexingStatus.tsx
│   │   │   ├── ReindexForm.tsx
│   │   │   ├── ReprocessForm.tsx
│   │   │   └── OperationLog.tsx
│   │   ├── dashboard/
│   │   │   ├── StatusBanner.tsx
│   │   │   └── SystemOverview.tsx
│   │   └── shared/
│   │       ├── Address.tsx
│   │       ├── EmptyState.tsx
│   │       ├── ErrorState.tsx
│   │       └── ConfirmDialog.tsx
│   ├── pages/
│   │   ├── Dashboard.tsx
│   │   ├── Contracts.tsx
│   │   ├── Tokens.tsx
│   │   ├── Jobs.tsx
│   │   ├── SystemInfo.tsx
│   │   └── Login.tsx
│   ├── hooks/
│   │   ├── useAuth.ts
│   │   └── useKeyboardShortcuts.ts
│   ├── lib/
│   │   ├── utils.ts
│   │   └── schemas.ts
│   ├── App.tsx
│   └── main.tsx
├── public/
│   └── favicon.svg
├── package.json
├── tailwind.config.ts
├── tsconfig.json
├── vite.config.ts
└── .env.example
```

---

## Shared Components

### `<Address value="0x9641..." />`
Renders monospace truncated address. Click to copy. Shows toast "Copied 0x9641..." Tooltip shows full address on hover.

### `<EmptyState icon={...} title="..." action={...} />`
Centered message with optional icon and CTA button. Used on every page for zero-results state.

### `<ErrorState error={...} onRetry={...} />`
Red-tinted message with error description and retry button. Used when API calls fail.

### `<ConfirmDialog title="..." description="..." confirmText="DELETE" onConfirm={...} />`
For destructive actions. Optional `typeToConfirm` prop requires user to type a specific word.

---

## API Endpoints Per Page

| Page | Endpoints |
|------|-----------|
| Dashboard | `GET /admin/diagnostics`, `GET /about/ethereum-rpc`, `GET /about/indexing` |
| Contracts | `GET /contracts/`, `POST /admin/contracts`, `PUT /admin/contracts/{addr}`, `DELETE /admin/contracts/{addr}`, `POST /admin/contract-abis`, `PUT /admin/contract-abis/{id}`, `DELETE /admin/contract-abis/{id}` |
| Tokens | `GET /tokens/`, `POST /admin/tokens`, `PUT /admin/tokens/{addr}` |
| Jobs | `GET /admin/jobs`, `POST /admin/jobs/reindex-safe-events`, `POST /admin/jobs/reindex-erc20`, `POST /admin/jobs/reprocess-safes` |
| System Info | `GET /about/`, `GET /about/singletons`, `GET /about/deployments`, `GET /admin/indexers`, `GET /admin/worker` |

---

## Design Principles

1. **Status first** — The dashboard answers "is something broken?" in 3 seconds
2. **Palmera identity, utility execution** — Brand colors and fonts, but no marketing decoration (no glow, no glass, no gradient text)
3. **Honest hierarchy** — Destructive actions look dangerous. Safe actions look calm. Status colors mean something.
4. **Dense and scannable** — Small text, tight tables, monospace data. Operators read fast.
5. **States are designed** — Empty, loading, error, and success states are first-class, not afterthoughts
6. **No animation tax** — CSS transitions only, never blocking. Content appears instantly.

---

## Implementation Phases

| Phase | Scope | Effort |
|-------|-------|--------|
| 1 | Vite setup + Login + Dashboard (status banner) | 1 day |
| 2 | Contracts page (CRUD + ABI) | 1 day |
| 3 | Tokens page (bulk select + flag toggle) | 0.5 day |
| 4 | Jobs page (reindex + reprocess with type-to-confirm) | 0.5 day |
| 5 | System Info + keyboard shortcuts + polish | 0.5 day |

---

## Future: Multi-Chain Support

**Status:** Not implemented in Phase 1. Documented here so architecture decisions don't block it.

### Vision

A single admin panel managing multiple Safe Transaction Service instances across different chains (Sonic, Ethereum, Polygon, Base, etc.). Each chain runs its own Rust indexer with its own database, but operators manage all of them from one UI.

### Architecture Implications for Phase 1

Build Phase 1 with these constraints so multi-chain is additive, not a rewrite:

1. **API client must accept a base URL parameter** — don't hardcode `VITE_API_URL` deep in components. The `adminFetch` client should take a `baseUrl` argument:
   ```typescript
   // Phase 1: single chain
   const client = createApiClient(import.meta.env.VITE_API_URL);

   // Future: per-chain clients
   const clients = chains.map(c => createApiClient(c.apiUrl));
   ```

2. **TanStack Query keys must include chain context** — prefix all query keys with a chain identifier so cache isolation is free:
   ```typescript
   // Phase 1
   useQuery({ queryKey: ['diagnostics'], ... })

   // Future-proof (do this in Phase 1)
   useQuery({ queryKey: [chainId, 'diagnostics'], ... })
   ```

3. **Routes should allow a chain prefix** — structure routes so `/chains/:chainId/...` is a natural evolution:
   ```
   // Phase 1: /contracts
   // Future: /chains/146/contracts  or  chain switcher in header
   ```

4. **Store chain config in a type, not loose env vars**:
   ```typescript
   interface ChainConfig {
     id: string;           // "146"
     name: string;         // "Sonic"
     apiUrl: string;       // "https://api.sonic.keypersafe.xyz"
     adminKey: string;     // stored per-chain in localStorage
   }

   // Phase 1: single chain from env
   // Future: array of chains from a config endpoint or local config
   ```

5. **Admin API key is per-chain** — different indexer instances may have different keys. Store as `admin_api_key_146` not just `admin_api_key` in localStorage.

### Multi-Chain UI Concept (Phase 2+)

```
+-----------------------------------------------------------+
| [Palmera logo]  Safe TX Admin     [Sonic v] [+ Add Chain] |
+------+----------------------------------------------------+
|      |                                                    |
| Dash |  Dashboard shows aggregated status:                |
| Con  |                                                    |
| Tok  |  +-------+--------+--------+--------+             |
| Jobs |  | Chain | Status | Block  | Safes  |             |
| ---- |  +-------+--------+--------+--------+             |
| Sys  |  | Sonic | Synced | 65.5M  | 6,604  |             |
|      |  | Base  | Behind | 12.1M  |   892  |             |
|      |  | Poly  | Synced | 55.2M  | 3,201  |             |
|      |  +-------+--------+--------+--------+             |
|      |                                                    |
+------+----------------------------------------------------+
```

- **Chain switcher** in the header (dropdown) — selects which chain's data to show on all pages
- **Aggregated dashboard** — shows all chains' status at a glance, click a row to drill into that chain
- **All other pages** stay single-chain scoped — contracts, tokens, jobs are per-chain
- **Chain config** stored locally or fetched from a meta-config endpoint

### What NOT to Build in Phase 1

- No chain switcher UI
- No chain config management
- No cross-chain aggregation
- No multi-key storage

Just follow the four constraints above so the code doesn't fight you later.

---

## Removed Complexity (vs. original spec)

| Removed | Why |
|---------|-----|
| Gradient text on headings | Marketing decoration, hurts readability in utility context |
| `backdrop-blur` on header/modals | Visual noise, no functional benefit for ops tool |
| Ambient glow / radial gradients | AI dashboard cliche, adds nothing to an admin panel |
| `rounded-full` pill buttons | Consumer landing page aesthetic, not professional tool |
| Card hover scale animations | Unnecessary motion, distracting when scanning data |
| Framer Motion dependency | 30kb for two animations that CSS handles fine |
| Footer status bar | Redundant with dashboard, wastes vertical space |
| Three stat cards hero layout | AI dashboard cliche, replaced with single status banner |
| Stats card `backdrop-blur-sm` | Glass morphism is decorative, not functional here |
| `shadow-lg shadow-primary/50` glow | Glow shadows are marketing-site effects |

---

## API Reference

_(Unchanged from original — see full endpoint docs at the bottom of this file)_

### Admin Endpoints (all require `X-Admin-Key` header)

**POST /api/v1/admin/contracts** — Create/upsert contract
```json
{ "address": "0x...", "name": "string", "displayName": "string", "abiId": 1, "trustedForDelegateCall": true }
```
Response: 201

**PUT /api/v1/admin/contracts/{address}** — Update (all fields optional)
Response: 200 | 404

**DELETE /api/v1/admin/contracts/{address}**
Response: 204 | 404

**POST /api/v1/admin/contract-abis** — Create ABI
```json
{ "description": "string", "relevance": 100, "abi": [...] }
```
Response: 201 `{ "id": 42 }`

**PUT /api/v1/admin/contract-abis/{id}** — Update (all fields optional)
Response: 200 | 404

**DELETE /api/v1/admin/contract-abis/{id}**
Response: 204 | 404

**POST /api/v1/admin/tokens** — Create or upsert token
```json
{ "address": "0x...", "name": "USDC", "symbol": "USDC", "decimals": 6, "logoUri": "https://...", "trusted": true }
```
Response: 201 Created

**PUT /api/v1/admin/tokens/{address}** — Update flags
```json
{ "trusted": true, "spam": false, "eventsBugged": false }
```
Response: 200 | 404

**GET /api/v1/admin/jobs** — Indexing status + counts

**POST /api/v1/admin/jobs/reindex-safe-events** — `{ "fromBlock": N }`

**POST /api/v1/admin/jobs/reindex-erc20** — `{ "fromBlock": N }`

**POST /api/v1/admin/jobs/reprocess-safes** — `{ "addresses": [] }`

**GET /api/v1/admin/diagnostics** — Full system health

**GET /api/v1/admin/indexers** — Per-indexer cursors, proxy factories, master copies, block stats, reorg data

**GET /api/v1/admin/worker** — Worker heartbeats, job run history (from Redis), adaptive batch limits

### Public Endpoints (no auth)

`GET /about/` · `GET /about/indexing` · `GET /about/singletons` · `GET /about/ethereum-rpc` · `GET /about/deployments` · `GET /contracts/` · `GET /contracts/{addr}` · `GET /tokens/` · `GET /tokens/{addr}` · `GET /tokens/lists`
