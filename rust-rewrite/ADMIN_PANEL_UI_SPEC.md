# Safe Transaction Service — Admin Panel UI Specification

## Context

Internal operations panel for the Rust blockchain indexer. Used by infrastructure operators to monitor indexing health, manage contract ABIs, flag tokens, look up Safe details, and trigger reindex operations. Typically accessed during incidents or routine maintenance — clarity and speed matter more than visual impression.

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
| Auth | `Authorization: Bearer <key>` header, key stored in `localStorage` per chain |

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

Only used for dashboard stats and stat displays. Simple:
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
| Safe |                                                    |
| ---- |                                                    |
| Sys  |                                                    |
|      |                                                    |
+------+----------------------------------------------------+
```

- **Sidebar** (200px): `bg-surface-alt`, compact nav. Active: `text-primary bg-primary/5 border-l-2 border-primary`. Inactive: `text-text-secondary hover:text-white`.
  - Nav items: Dashboard, Contracts, Tokens, Jobs, Safe Lookup (separator) System Info.
  - **Error badge**: Dashboard nav item shows a red pill badge (`bg-danger/20 text-danger rounded-full text-xs font-mono`) when recent errors > 0. Shows count or "99+" if over 99.
- **Header** (48px): `bg-surface border-b border-primary/10`. Palmera logo (small), "Safe TX Admin" text, chain badge `bg-primary/10 text-primary text-xs rounded px-2 py-0.5`, environment badge (DEV/STAGING when applicable), lock icon to logout.
- **Environment badge**: Auto-detected from hostname — blue "DEV" for localhost, yellow "STAGING" for staging/test hostnames, hidden in production.
- **Content**: `bg-background p-6 max-w-6xl`

No footer. Sync status lives in the dashboard, not a persistent bar.

### Keyboard Shortcuts

| Shortcut | Action |
|----------|--------|
| `Cmd+K` / `Ctrl+K` | Open command palette (navigation + actions + address lookup) |
| `Esc` | Close dialog / command palette |
| `Ctrl+Enter` | Submit form |

---

### Page 1: Dashboard (`/`)

**Purpose:** Answer "is the indexer healthy?" in under 3 seconds.

**Distilled layout** — shows only what matters based on health status:

```
HEALTHY STATE:
+-----------------------------------------------------+
|  Dashboard                                           |
+-----------------------------------------------------+
|  +------------------------------------------------+ |
|  |  [green] All systems operational                | |
|  |  6,604 Safes · 207K txs · Block 65.5M          | |
|  +------------------------------------------------+ |
+-----------------------------------------------------+

UNHEALTHY STATE:
+-----------------------------------------------------+
|  Dashboard                                           |
+-----------------------------------------------------+
|  +------------------------------------------------+ |
|  |  [red] Indexer stalled                          | |
|  |  6,604 Safes · 207K txs · Block 65.5M          | |
|  |  > ERC20: 31M blocks behind        [click→Jobs] | |
|  |  > SafeEvents: 20M blocks behind   [click→Jobs] | |
|  +------------------------------------------------+ |
|                                                      |
|  Recent Errors (3)                    [links→System] |
|  +------------------------------------------------+ |
|  | check_sync_status  2m ago                       | |
|  | erc20_indexer       15m ago                     | |
|  +------------------------------------------------+ |
|                                                      |
|  Unhealthy Indexers Only                             |
|  +----------------+----------+---------+-----------+ |
|  | ERC20          | 10.1M    | Stalled | 31M       | |
|  | SafeEvents     | 21.4M    | Stalled | 20M       | |
|  +----------------+----------+---------+-----------+ |
+-----------------------------------------------------+
```

**Status banner** is the first thing you see:
- **Green**: "All systems operational" — compact one-line summary with safe count, tx count, block height. No indexer table, no DB counts — keep it clean.
- **Yellow**: "Indexing behind" — any indexer > 100 blocks behind chain head
- **Red**: "Indexer stalled" — any indexer > 10,000 blocks behind, or RPC unreachable

When yellow/red:
- Banner expands to show which indexer is behind, with clickable links to `/jobs?reindex={name}` for quick action.
- **Errors feed appears immediately below** the banner (above SystemOverview), not at the bottom. Job names link to `/system?tab=worker`.
- SystemOverview shows **only unhealthy indexers** (filtered to `behind > 0`).

**Indexer data accuracy**: The `useJobs` hook fetches both `/admin/jobs` and `/admin/indexers` in parallel. The `/admin/indexers` endpoint provides actual SafeEvents cursor block numbers (missing from the `/admin/jobs` Django-compatible response).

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
|  +----------+------------------+-----------+-----+--+|
|  | Address  | Name             | ABI       |Trust| .|
|  +----------+------------------+-----------+-----+--+|
|  | 0x9641.. | MultiSendCallOnly| #1 MSCall |  *  |ED|
|  | 0x40A2.. | MultiSendCallOnly| #1 MSCall |  *  |ED|
|  | 0x3886.. | MultiSend        | #2 MSend  |  *  |ED|
|  | 0x5266.. | SafeMigration    | No ABI    |  *  |ED|
|  +----------+------------------+-----------+-----+--+|
|                                                      |
|  4 contracts                                         |
+-----------------------------------------------------+
```

- Addresses: `font-mono text-sm`, click to copy (toast: "Copied")
- **ABI column**: Shows linked ABI as a teal badge: `bg-primary/10 text-primary rounded text-xs` with format `#id` (mono) + description (sans). Shows "No ABI" in gray if none linked.
- **Search highlighting**: Matching text in the Name column is highlighted with `bg-warning/20` marks.
- **Sticky headers**: Table headers stay visible when scrolling via `sticky top-0 z-10`.
- Trust: Small teal dot if yes, gray dash if no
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
|  [0x________________________________ [v]] |
|  (Real-time validation feedback)          |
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

- **Address field** uses the `<AddressInput>` shared component with real-time validation (green checkmark when valid, red X with progressive hints when invalid).
- Validation: address must match `/^0x[a-fA-F0-9]{40}$/`. Name required. Inline error below field in red.

#### ABIs Tab

```
+-----------------------------------------------------+
|  Contract ABIs                          [+ Add ABI]  |
+-----------------------------------------------------+
|  [Contracts] [ABIs]                                  |
|                                                      |
|  +----+------------------+-----+-------+------------+|
|  | ID | Description      | Rel | Funcs | Actions    ||
|  +----+------------------+-----+-------+------------+|
|  |  1 | MultiSendCallOnly| 100 | 1     | [eye][E][D]||
|  |  2 | Safe MultiSend   | 100 | 2     | [eye][E][D]||
|  |  3 | SafeMigration    | 100 | 4     | [eye][E][D]||
|  +----+------------------+-----+-------+------------+|
|                                                      |
|  3 ABIs                                              |
+-----------------------------------------------------+
```

- **Funcs column**: Count of `type === 'function'` entries in the ABI JSON array
- **View button** (eye icon): Opens **ABI Viewer Dialog** — modal showing formatted JSON with:
  - Header: `#id description`, relevance
  - Copy button (copies full JSON to clipboard, shows "Copied" feedback)
  - Close button
  - Scrollable `<pre>` with `font-mono text-xs` formatted JSON
  - Max height `80vh`
- **Add/Edit dialog**: Includes a plain `<textarea>` with `font-mono` for JSON input. Format/Minify buttons. Live validation showing entry count. Save disabled when JSON is invalid.

---

### Page 3: Tokens (`/tokens`)

```
+-----------------------------------------------------+
|  Tokens (3,052)                    [+ Add Token]     |
+-----------------------------------------------------+
|                                                      |
|  [Search name/symbol/address...]  [Trusted v] [Spam v]|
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

- **Checkbox column** for bulk selection
- **Bulk actions bar** appears when 1+ tokens selected: "Mark Trusted", "Mark Spam", "Clear Flags"
- **Server-side search** with 300ms debounce (not client-side filtering)
- **Search by address**: Search box matches token name, symbol, AND address (partial hex match via `encode(address, 'hex') ILIKE`)
- **Inline flag toggle**: Click the dot in Trust/Spam column to toggle directly (no dialog). Shows loading spinner briefly.
- **Search highlighting**: Matching text in Name and Symbol columns is highlighted with `bg-warning/20` marks.
- **Sticky headers**: Table headers stay visible when scrolling via `sticky top-0 z-10`.
- **Add Token dialog**: Opens dialog with fields:
  - Address: Uses `<AddressInput>` shared component with real-time validation
  - Name (required)
  - Symbol (required)
  - Decimals (default 18)
  - Logo URI (optional)
  - Trusted checkbox
  - Calls `POST /api/v1/admin/tokens`. Upserts on conflict.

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
|  -- Reindex ---------------------------------------- |
|                                                      |
|  SafeEvents from block: [________]  [Reindex]        |
|  [v] Reindex started successfully                    |
|                                                      |
|  ERC20 from block:      [________]  [Reindex]        |
|                                                      |
|  -- Danger Zone ------------------------------------ |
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
|  -- Recent Operations ------------------------------- |
|  14:23  Reindex SafeEvents from block 0 -> OK       |
|  14:20  Reprocess all Safes -> OK                    |
|                                                      |
+-----------------------------------------------------+
```

**Deep link support**: Accepts URL params `?reindex=SafeEvents&fromBlock=12345`. When present, the matching reindex row is highlighted with `ring-2 ring-primary/30` (auto-fades after 3s) and the block input is pre-filled. Used by Dashboard anomaly links and SystemInfo indexer cursor links.

**Diagnostics & Tools section** (below Danger Zone): Exposes CLI diagnostic commands via the admin API.
- **Service Setup** (read-only): Shows master copies, proxy factories, indexing cursors, chain initialization status. Data from `GET /admin/jobs/setup-status`.
- **Check Chain ID**: Validates RPC chain ID matches DB. Button triggers `POST /admin/jobs/check-chainid`. Shows match/mismatch with config and DB values.
- **Check Index Problems**: Counts Safes, status rows, nonce > 0 entries. Button triggers `POST /admin/jobs/check-index-problems`. Reports drift summary with CLI instructions for full verification.
- **Backfill EthereumTx**: Counts stub transactions needing RPC enrichment. Button triggers `POST /admin/jobs/backfill-ethereum-tx`. Shows count with CLI instructions for actual processing.
- All actions log results to the Operation Log.

**Visual escalation:**
- **Reindex buttons**: Standard secondary style. Recoverable operation.
  - **Inline feedback**: After submit, shows success (green CheckCircle + message) or error (red XCircle + message) below the form row. Auto-dismisses after 8 seconds. No page reload needed.
  - Loading state: Button shows spinner + "Reindexing..." text, disabled until complete.
- **Reprocess button**: `bg-danger/10 text-danger border border-danger/20`. Has its own "Danger Zone" section with `border-l-4 border-danger` left accent.
- **Reprocess confirmation**: Two-step. First click shows dialog: "This will delete all SafeStatus rows. Type REPROCESS to confirm." Input field must match exactly. [Cancel] [Confirm]

**Behind column**: Number colored — `text-success` if 0, `text-warning` if 1-100, `text-danger` if >100.

**Recent operations**: Stored in `localStorage`. Max 20 entries. Shows timestamp, operation description, result (OK/Error). Errors show in `text-danger`.

---

### Page 5: Safe Lookup (`/safe`)

**Purpose:** Look up a specific Safe address to inspect its current status, creation info, and on-chain activity.

```
+-----------------------------------------------------+
|  Safe Lookup                                         |
+-----------------------------------------------------+
|                                                      |
|  [0x________________________________ [v]]  [Search]  |
|                                                      |
|  +------------------------------------------------+ |
|  | SAFE ADDRESS                                    | |
|  | 0x023C58cA6E2c3Fc09cE959...                     | |
|  +------------------------------------------------+ |
|                                                      |
|  Current Status                                      |
|  +--------+ +----------+ +--------+ +---------+     |
|  | Nonce  | | Threshold| | Owners | | Modules |     |
|  |  47    | |  2 of 3  | |   3    | |    1    |     |
|  +--------+ +----------+ +--------+ +---------+     |
|                                                      |
|  Master Copy (Singleton)                             |
|  0x29fc...                                           |
|                                                      |
|  Owners                                              |
|  * 0xabc1...                                         |
|  * 0xdef2...                                         |
|  * 0x7890...                                         |
|                                                      |
|  Enabled Modules                                     |
|  * 0xmod1...                                         |
|                                                      |
|  Guard              Fallback Handler                 |
|  None               0xfallback...                    |
|                                                      |
|  Creation                                            |
|  +-------------------+--------------------------+    |
|  | Created           | 2024-01-15 14:30:00      |    |
|  | Transaction       | 0xtxhash...              |    |
|  | Factory           | 0xfactory...             |    |
|  | Master Copy       | 0xmaster...              |    |
|  +-------------------+--------------------------+    |
|                                                      |
|  Activity                                            |
|  +-------------------+  +------------------+         |
|  | Multisig Txs: 47  |  | ERC20 Txfrs: 312|         |
|  +-------------------+  +------------------+         |
|                                                      |
+-----------------------------------------------------+
```

- **URL param support**: Accepts `?address=0x...` to auto-trigger search on load. Used by Command Palette address detection.
- **Search input**: Uses `<AddressInput>` shared component with real-time validation (green checkmark/red X + progressive error messages).
- **Search button**: Disabled until address is valid. Shows search icon.
- **Not found state**: Red-tinted banner: "Safe not found. No Safe contract found at address 0x... Verify the address and try again." with AlertTriangle icon.
- **Empty state** (no search yet): Centered Search icon + "Enter a Safe address above to view its status, creation info, and activity."
- **Results layout**:
  - Status section: Inline `<KeyValue>` pairs (Nonce, Threshold "X of Y", Owners count, Modules count) — compact 2-column grid, not stat cards (reference data, not monitoring metrics)
  - Master Copy: Address component (click to copy)
  - Owners list: Bullet points with Address components
  - Modules list: Shown only if modules > 0
  - Guard & Fallback: 2-column grid, "None" if not set
  - Creation: Table with Created date, Transaction hash, Factory, Master Copy
  - Activity: Stat cards for Multisig Transactions, ERC20 Transfers, Last Activity date

**Data source**: `GET /api/v1/admin/safe/{address}`

---

### Page 6: System Info (`/system`)

The operational overview page, organized into **4 tabs** with URL-driven tab state (`?tab=worker`). Deep-linkable from Dashboard and Jobs pages.

**Data sources**: `GET /admin/worker`, `GET /admin/indexers`, `GET /admin/rpc-health`, `GET /admin/db-stats`, `GET /about/`, `GET /about/singletons`, `GET /about/deployments`

```
+-----------------------------------------------------+
|  System Info                                         |
+-----------------------------------------------------+
|  [Worker] [Indexing] [Infrastructure] [Config]       |
|  ─────────────────────────────────────────────       |
|                                                      |
|  (active tab content)                                |
+-----------------------------------------------------+
```

#### Tab 1: Worker (`?tab=worker`)
- **Shard heartbeats**: Green pulsing dot = alive, red = offline. Shows "Shard 0: 5s ago". Dead heartbeats sort before alive (**anomaly-first**).
  - "No worker heartbeats detected. Is the worker running?" when empty.
- **Adaptive batch limits**: Indexer name (sans) + batch size (mono) badges (e.g., `safe_events` `5,273`).
- **Job schedule table** (sticky headers): All 16 registered jobs. **Error jobs sort to top** (anomaly-first).
  - Job name (sans, not mono — human-readable)
  - Schedule, Queue badge, Last Run, Duration (ms, mono), Status badge
  - Row hover shows error text in `title`
- Auto-refresh: 10s

#### Tab 2: Indexing (`?tab=indexing`)
**Anomaly-first**: If unconfirmed blocks exist, Blocks & Reorgs renders above Indexer Cursors. Cursors with `behind > 0` sort first.

- **Indexer Cursors** (auto-refresh 15s): Chain head + table (SafeEvents, ERC20, ProxyFactory) with block, behind (color-coded via shared `getStatusColor`), status, shard. "Reindex from here" links per row → `/jobs?reindex={name}&fromBlock={block}`.
- **Blocks & Reorgs**: Inline `<KeyValue>` for Total Blocks, Confirmed, Reorg Window. `<AlertMetric severity="yellow">` for Unconfirmed when > 0. Warning banner for reorg risk.

#### Tab 3: Infrastructure (`?tab=infra`)
**Anomaly-first**: If any RPC endpoint is unhealthy, RPC section renders above Database.

- **RPC Endpoints** (auto-refresh 30s, sticky headers): URL (mono), Block, Latency (color-coded), Chain ID, Status dot. Unhealthy endpoints sort first.
- **Database** (auto-refresh 30s, sticky headers): Inline `<KeyValue>` for DB Size and Active Connections (not stat cards). Table sizes with name (mono), rows, data/index/total sizes.

#### Tab 4: Config (`?tab=config`)
- **API Connection**: URL (readonly), masked key with show/hide, Test button
- **Service Info**: Name, version, L2 mode, reorg blocks — key-value grid
- **Master Copies**: Table with address, version, L2 flag, last indexed block
- **Deployments**: Grouped by version with contract names

All tabs have independent loading skeletons and error states with retry buttons.

---

## Auth Flow

1. No key in `localStorage` -> show login page
2. Login page: Palmera logo (`text-2xl font-bold text-primary`), environment badge (DEV/STAGING), single input "Admin API Key", [Connect] button, "Connecting to: {apiUrl}" below form
3. On submit: call `GET /api/v1/admin/diagnostics` with `Authorization: Bearer <key>` header
4. **Success (200)**: Store key as `admin_api_key_{chainId}`, redirect to dashboard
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

function getChainId(): string {
  return localStorage.getItem('admin_chain_id') || '146';
}

async function adminFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const chainId = getChainId();
  const key = localStorage.getItem(`admin_api_key_${chainId}`);
  const res = await fetch(`${API_BASE}${path}`, {
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...(key ? { Authorization: `Bearer ${key}` } : {}),
      ...options?.headers,
    },
  });

  if (res.status === 403) {
    localStorage.removeItem(`admin_api_key_${chainId}`);
    window.location.href = '/login';
    throw new ApiError(403, 'Unauthorized');
  }

  if (!res.ok) {
    const body = await res.text();
    throw new ApiError(res.status, body);
  }

  // Handle empty-body 201/204 responses (e.g., contract create)
  if (res.status === 204 || res.status === 201) {
    const text = await res.text();
    if (!text) return undefined as T;
    return JSON.parse(text);
  }

  return res.json();
}
```

---

## Project Structure

```
admin-panel/
├── src/
│   ├── api/
│   │   ├── client.ts          # adminFetch wrapper, getChainId, ApiError
│   │   ├── contracts.ts       # Contract + ABI CRUD queries/mutations
│   │   ├── tokens.ts          # Token queries/mutations
│   │   ├── jobs.ts            # Job control queries/mutations
│   │   ├── diagnostics.ts     # Diagnostics, worker, RPC, DB queries
│   │   └── safeLookup.ts      # Safe lookup query
│   ├── components/
│   │   ├── layout/
│   │   │   ├── Sidebar.tsx        # Nav with error badge
│   │   │   ├── Header.tsx         # Chain badge + environment badge
│   │   │   ├── Shell.tsx
│   │   │   └── CommandPalette.tsx  # Navigation + actions + address lookup
│   │   ├── contracts/
│   │   │   ├── ContractTable.tsx   # ABI badge, search highlighting, sticky headers
│   │   │   ├── ContractDialog.tsx  # Uses AddressInput
│   │   │   ├── AbiTable.tsx        # Eye icon for JSON viewer
│   │   │   └── AbiDialog.tsx       # Format/Minify, live validation
│   │   ├── tokens/
│   │   │   ├── TokenTable.tsx      # Search highlighting, sticky headers
│   │   │   ├── TokenBulkActions.tsx
│   │   │   ├── TokenFlagToggle.tsx
│   │   │   └── TokenDialog.tsx     # Add token with AddressInput
│   │   ├── jobs/
│   │   │   ├── IndexingStatus.tsx  # Shared status utilities
│   │   │   ├── ReindexForm.tsx     # Deep link support, inline feedback
│   │   │   ├── ReprocessForm.tsx
│   │   │   ├── CliToolsSection.tsx # Diagnostics: chain ID, index problems, backfill, setup status
│   │   │   └── OperationLog.tsx
│   │   ├── dashboard/
│   │   │   ├── StatusBanner.tsx    # Compact healthy, deep links unhealthy
│   │   │   └── SystemOverview.tsx  # showOnlyUnhealthy filter
│   │   ├── system/
│   │   │   ├── WorkerTab.tsx       # Heartbeats + job schedule (anomaly-first)
│   │   │   ├── IndexingTab.tsx     # Cursors + blocks/reorgs (anomaly-first)
│   │   │   ├── InfrastructureTab.tsx # RPC + DB stats (anomaly-first)
│   │   │   └── ConfigTab.tsx       # API + service + master copies + deployments
│   │   └── shared/
│   │       ├── Address.tsx         # Monospace, click-to-copy, tooltip
│   │       ├── AddressInput.tsx    # Real-time validation component
│   │       ├── AlertMetric.tsx     # Color-coded alert container
│   │       ├── ConfirmDialog.tsx   # Optional typeToConfirm prop
│   │       ├── EmptyState.tsx
│   │       ├── EnvironmentBadge.tsx # DEV/STAGING auto-detection
│   │       ├── ErrorState.tsx
│   │       ├── Highlight.tsx       # Search text highlighting
│   │       ├── KeyValue.tsx        # Inline label-value pairs
│   │       ├── StatCard.tsx        # Monitoring metric card
│   │       ├── StatusDot.tsx
│   │       └── Tabs.tsx            # URL-driven tab navigation
│   ├── pages/
│   │   ├── Dashboard.tsx           # Distilled: compact when healthy, anomalies when not
│   │   ├── Contracts.tsx           # Tabs: Contracts + ABIs
│   │   ├── Tokens.tsx              # Token list + Add Token button
│   │   ├── Jobs.tsx                # Deep link params + Reindex + Reprocess
│   │   ├── SafeLookup.tsx          # URL param support + KeyValue status
│   │   ├── SystemInfo.tsx          # Slim orchestrator: 4 tabs
│   │   └── Login.tsx               # Palmera branding + environment badge
│   ├── hooks/
│   │   ├── useAuth.ts
│   │   └── useKeyboardShortcuts.ts
│   ├── lib/
│   │   ├── utils.ts              # formatAddress, formatNumber, formatBytes, formatDate
│   │   ├── indexerStatus.ts      # Shared: getStatusColor, getStatusLabel, getOverallStatus, statusBadge
│   │   └── schemas.ts            # Zod validation schemas
│   ├── App.tsx
│   └── main.tsx
├── public/
│   └── favicon.svg
├── Dockerfile                     # Multi-stage: node:22 build → nginx:alpine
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

### `<AddressInput value={...} onChange={...} />`
Real-time Ethereum address validation input. Used in Contract Dialog, Token Dialog, and Safe Lookup.
- Progressive feedback as user types:
  - "Must start with 0x" (if no prefix)
  - "Invalid hex characters" (if non-hex after 0x)
  - "12 more chars needed" (counting down)
  - Green CheckCircle when valid 42-char address
  - Red XCircle with error message when invalid
- Border color changes: `border-danger/50` (invalid), `border-success/50` (valid), `border-primary/10` (neutral)
- Exports `ETH_ADDRESS_REGEX` for use in other components

### `<EmptyState icon={...} title="..." action={...} />`
Centered message with optional icon and CTA button. Used on every page for zero-results state.

### `<ErrorState error={...} onRetry={...} />`
Red-tinted message with error description and retry button. Used when API calls fail.

### `<ConfirmDialog title="..." description="..." confirmText="DELETE" onConfirm={...} />`
For destructive actions. Optional `typeToConfirm` prop requires user to type a specific word.

### `<StatusDot alive={boolean} />`
Simple colored dot indicator for health status.

### `<StatCard label="..." value="..." color="..." />`
Monitoring metric card: uppercase label + large mono value. Used only for metrics that change and need watching (activity counts). Not for reference data.

### `<KeyValue label="..." value="..." mono={boolean} />`
Inline label-value pair for reference data: `flex items-baseline gap-3`, label in uppercase secondary text, value in body text. No card wrapper. Used for Safe status (Nonce, Threshold), DB stats, block counts.

### `<AlertMetric label="..." value="..." severity="red|yellow|neutral" />`
Color-coded container for alert-worthy metrics. Tinted background (red/yellow) when unhealthy, neutral surface when ok. Used for Unconfirmed blocks count.

### `<Tabs tabs={[...]} activeTab="..." onChange={...} />`
Horizontal tab bar with underline indicator. Active: `text-primary` with bottom border. Supports optional badge (number or warning icon). Tab state is URL-driven via `useSearchParams`.

### `<Highlight text="..." query="..." />`
Search result highlighting. Splits text on regex match of query, wraps matches in `<mark className="bg-warning/20 text-text rounded px-0.5">`. Queries < 2 chars pass through unchanged. Used in Token and Contract table search.

### `<EnvironmentBadge />`
Auto-detects environment from `window.location.hostname`: blue "DEV" for localhost, yellow "STAGING" for staging/test hostnames, hidden in production. Shown in Header and Login page.

---

## API Endpoints Per Page

| Page | Endpoints |
|------|-----------|
| Dashboard | `GET /admin/jobs`, `GET /admin/indexers` (parallel, for accurate SafeEvents cursor), `GET /about/ethereum-rpc`, `GET /admin/errors` |
| Contracts | `GET /contracts/`, `POST /admin/contracts`, `PUT /admin/contracts/{addr}`, `DELETE /admin/contracts/{addr}`, `GET /admin/contract-abis`, `POST /admin/contract-abis`, `PUT /admin/contract-abis/{id}`, `DELETE /admin/contract-abis/{id}` |
| Tokens | `GET /tokens/`, `POST /admin/tokens`, `PUT /admin/tokens/{addr}` |
| Jobs | `GET /admin/jobs`, `POST /admin/jobs/reindex-safe-events`, `POST /admin/jobs/reindex-erc20`, `POST /admin/jobs/reprocess-safes`, `POST /admin/jobs/backfill-ethereum-tx`, `POST /admin/jobs/check-chainid`, `POST /admin/jobs/check-index-problems`, `GET /admin/jobs/setup-status` |
| Safe Lookup | `GET /admin/safe/{address}` |
| System Info | `GET /about/`, `GET /about/singletons`, `GET /about/deployments`, `GET /admin/indexers`, `GET /admin/worker`, `GET /admin/rpc-health`, `GET /admin/db-stats` |

---

## Design Principles

1. **Status first** — The dashboard answers "is something broken?" in 3 seconds. Healthy = compact. Unhealthy = anomalies only.
2. **Anomaly-first** — Problems surface to the top. Healthy data hides. Error jobs sort first. Unhealthy RPCs sort first.
3. **Cross-page navigation** — Clicking an anomaly takes you to the fix. Dashboard→Jobs, Cursors→Reindex, Errors→Worker tab.
4. **Palmera identity, utility execution** — Brand colors and fonts, but no marketing decoration (no glow, no glass, no gradient text)
5. **Honest hierarchy** — Destructive actions look dangerous. Safe actions look calm. Status colors mean something. `font-mono` only on machine data.
6. **Dense and scannable** — Small text, tight tables, sticky headers. Operators read fast.
7. **States are designed** — Empty, loading, error, and success states are first-class, not afterthoughts
8. **No animation tax** — CSS transitions only, never blocking. Content appears instantly.

---

## Implementation Phases

| Phase | Scope | Status |
|-------|-------|--------|
| 1 | Vite setup + Login + Dashboard (status banner + errors feed) | Done |
| 2 | Contracts page (CRUD + ABI viewer) | Done |
| 3 | Tokens page (bulk select + flag toggle + add token + address search) | Done |
| 4 | Jobs page (reindex with inline feedback + reprocess with type-to-confirm) | Done |
| 5 | System Info (9 sections: API, Worker, Cursors, Blocks, DB, RPC, Service, MC, Deploy) | Done |
| 6 | Safe Lookup page (address validation + status/creation/activity) | Done |
| 7 | Sidebar error badge + keyboard shortcuts + polish | Done |
| **UI v2** | Design critique improvements | **Done** |
| 8 | Dashboard distill: compact healthy state, anomalies-first unhealthy state | Done |
| 9 | SystemInfo tabs: 4 tabs (Worker/Indexing/Infra/Config), anomaly-first ordering | Done |
| 10 | Deep links: Dashboard→Jobs, IndexerCursors→Jobs, ErrorFeed→SystemInfo | Done |
| 11 | Break StatCard monoculture: KeyValue for reference data, AlertMetric for alerts | Done |
| 12 | Shared utilities: indexerStatus.ts, Tabs, Highlight, EnvironmentBadge | Done |
| 13 | Command Palette: action commands + address detection with inline preview | Done |
| 14 | Login branding: larger logo, environment badge, connection URL | Done |
| 15 | Search highlighting in Token and Contract tables | Done |
| 16 | Sticky table headers for long-scrolling tables | Done |
| 17 | font-mono audit: removed from human-readable text | Done |
| **Bugfix** | Fix SafeEvents cursor: smallint cast + parallel /admin/indexers fetch | Done |

---

## Future: Multi-Chain Support

**Status:** Not implemented in Phase 1. Documented here so architecture decisions don't block it.

### Vision

A single admin panel managing multiple Safe Transaction Service instances across different chains (Sonic, Ethereum, Polygon, Base, etc.). Each chain runs its own Rust indexer with its own database, but operators manage all of them from one UI.

### Architecture Implications (already implemented)

1. **API client accepts a base URL parameter** — `createApiClient(baseUrl)` pattern, not hardcoded deep in components.

2. **TanStack Query keys include chain context** — all query keys prefixed with `chainId`:
   ```typescript
   useQuery({ queryKey: [chainId, 'diagnostics'], ... })
   ```

3. **Routes allow a chain prefix** — structure supports `/chains/:chainId/...` evolution.

4. **Chain config stored in a type**:
   ```typescript
   interface ChainConfig {
     id: string;           // "146"
     name: string;         // "Sonic"
     apiUrl: string;       // "https://api.sonic.keypersafe.xyz"
     adminKey: string;     // stored per-chain in localStorage
   }
   ```

5. **Admin API key is per-chain** — stored as `admin_api_key_146`, not just `admin_api_key`.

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
| Safe |  +-------+--------+--------+--------+             |
| ---- |  | Sonic | Synced | 65.5M  | 6,604  |             |
| Sys  |  | Base  | Behind | 12.1M  |   892  |             |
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
- No multi-key storage UI

Just follow the constraints above so the code doesn't fight you later.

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

### Admin Endpoints (all require `Authorization: Bearer <key>` header)

**POST /api/v1/admin/contracts** — Create/upsert contract
```json
{ "address": "0x...", "name": "string", "displayName": "string", "abiId": 1, "trustedForDelegateCall": true }
```
Response: 201 (empty body)

**PUT /api/v1/admin/contracts/{address}** — Update (all fields optional)
Response: 200 | 404

**DELETE /api/v1/admin/contracts/{address}**
Response: 204 | 404

**GET /api/v1/admin/contract-abis** — List all ABIs ordered by relevance
Response: 200 `[{ "id": 1, "description": "...", "relevance": 100, "abi": [...] }]`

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

**GET /api/v1/admin/jobs** — Indexing status + table counts

**POST /api/v1/admin/jobs/reindex-safe-events** — `{ "fromBlock": N }`
Response: 200 `{ "detail": "Reindex started from block N" }`

**POST /api/v1/admin/jobs/reindex-erc20** — `{ "fromBlock": N }`
Response: 200 `{ "detail": "Reindex started from block N" }`

**POST /api/v1/admin/jobs/reprocess-safes** — `{ "addresses": [] }`

**POST /api/v1/admin/jobs/backfill-ethereum-tx** — Count/inspect stub EthereumTx rows
```json
{ "batchSize": 200, "fromBlock": null, "addresses": [] }
```
Response: 200 `{ "detail": "...", "stubCount": N, "batchSize": N }`

**POST /api/v1/admin/jobs/check-chainid** — Validate RPC chain ID vs DB
Response: 200 `{ "configChainId": "146", "dbChainId": "146", "matches": true, "detail": "..." }`

**POST /api/v1/admin/jobs/check-index-problems** — Check nonce consistency
```json
{ "fix": false, "batchSize": 500 }
```
Response: 200 `{ "totalSafes": N, "safesWithStatus": N, "safesWithNonzeroNonce": N, "safesWithoutStatus": N, "detail": "..." }`

**GET /api/v1/admin/jobs/setup-status** — Service setup status
Response: 200 `{ "masterCopies": N, "proxyFactories": N, "indexingCursors": N, "chainInitialized": true, "detail": "..." }`

**GET /api/v1/admin/diagnostics** — Full system health

**GET /api/v1/admin/indexers** — Per-indexer cursors, proxy factories, master copies, block stats, reorg data

**GET /api/v1/admin/worker** — Worker heartbeats, job run history (from Redis), adaptive batch limits, cron schedule

**GET /api/v1/admin/errors** — Recent errors feed (last 50 from Redis)
Response: 200 `{ "count": 3, "errors": [{ "jobName": "...", "error": "...", "timestamp": "..." }] }`

**GET /api/v1/admin/rpc-health** — Multi-endpoint RPC health check
Response: 200 `{ "endpoints": [{ "url": "...", "blockNumber": N, "latencyMs": N, "chainId": N, "clientVersion": "...", "error": null, "healthy": true }] }`

**GET /api/v1/admin/db-stats** — Database size and table breakdown
Response: 200 `{ "dbSize": N, "activeConnections": N, "tables": [{ "name": "...", "totalBytes": N, "dataBytes": N, "indexBytes": N, "rowCount": N }] }`

**GET /api/v1/admin/safe/{address}** — Safe lookup (status, creation, activity)
Response: 200 `{ "safe": "0x...", "status": { "nonce": N, "threshold": N, "owners": [...], "modules": [...], "masterCopy": "0x...", "guard": null, "fallbackHandler": "0x..." }, "creation": { "created": "...", "transactionHash": "0x...", "factoryAddress": "0x...", "masterCopy": "0x..." }, "activity": { "multisigTransactionCount": N, "erc20TransferCount": N, "lastActivity": "..." } }`

### Public Endpoints (no auth)

`GET /about/` · `GET /about/indexing` · `GET /about/singletons` · `GET /about/ethereum-rpc` · `GET /about/deployments` · `GET /contracts/` · `GET /contracts/{addr}` · `GET /tokens/` · `GET /tokens/{addr}` · `GET /tokens/lists`
