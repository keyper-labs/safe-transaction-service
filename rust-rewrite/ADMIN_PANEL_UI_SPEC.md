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
|  Recent Errors (3)                                   |
|  +------------------------------------------------+ |
|  | check_sync_status  2m ago                       | |
|  | RPC timeout: request took > 30s                 | |
|  | ────────────────────────────────────────────    | |
|  | erc20_indexer       15m ago                     | |
|  | DB connection pool exhausted                    | |
|  +------------------------------------------------+ |
|                                                      |
+-----------------------------------------------------+
```

**Status banner** is the first thing you see:
- **Green**: "All systems operational" — all indexers synced, RPC responding
- **Yellow**: "Indexing behind" — any indexer > 100 blocks behind chain head
- **Red**: "Indexer stalled" — any indexer > 10,000 blocks behind, or RPC unreachable

When yellow/red, the banner expands to show which indexer is behind and by how many blocks.

**Recent Errors feed**: Shown below the system overview when errors exist (count > 0). Pulls from `GET /admin/errors` (auto-refresh 15s). Each entry shows:
- Job name (`font-mono text-danger`)
- Relative timestamp ("2m ago", "15m ago")
- Error message (truncated, full text on hover via `title`)
- Max 20 entries displayed, scrollable container (`max-h-64 overflow-y-auto`)
- Red-tinted border: `border-danger/20`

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
- **ABI column**: Shows linked ABI as a teal badge: `bg-primary/10 text-primary rounded text-xs font-mono` with format `#id description` (e.g., "#1 MultiSendCallOnly"). Shows "No ABI" in gray if none linked.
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

- **Search input**: Uses `<AddressInput>` shared component with real-time validation (green checkmark/red X + progressive error messages).
- **Search button**: Disabled until address is valid. Shows search icon.
- **Not found state**: Red-tinted banner: "Safe not found. No Safe contract found at address 0x... Verify the address and try again." with AlertTriangle icon.
- **Empty state** (no search yet): Centered Search icon + "Enter a Safe address above to view its status, creation info, and activity."
- **Results layout**:
  - Status section: 4 stat cards (Nonce, Threshold "X of Y", Owners count, Modules count)
  - Master Copy: Address component (click to copy)
  - Owners list: Bullet points with Address components
  - Modules list: Shown only if modules > 0
  - Guard & Fallback: 2-column grid, "None" if not set
  - Creation: Table with Created date, Transaction hash, Factory, Master Copy
  - Activity: Stat cards for Multisig Transactions, ERC20 Transfers, Last Activity date

**Data source**: `GET /api/v1/admin/safe/{address}`

---

### Page 6: System Info (`/system`)

The operational overview page. Nine sections showing API connection, worker health, indexer progress, reorg status, database stats, RPC endpoint health, service config, master copies, and deployments.

**Data sources**: `GET /admin/worker`, `GET /admin/indexers`, `GET /admin/rpc-health`, `GET /admin/db-stats`, `GET /about/`, `GET /about/singletons`, `GET /about/deployments`

#### API Connection
- URL display (readonly, from `VITE_API_URL`)
- Masked API key with show/hide toggle (Eye/EyeOff icons)
- **Test button**: Calls `GET /api/v1/about/` and shows green Check or red X inline with error message

#### Worker Status (auto-refresh 10s)
- **Shard heartbeats**: Green pulsing dot (`bg-success animate-pulse`) = alive, red dot = offline. Shows "Shard 0: 5s ago".
  - "No worker heartbeats detected. Is the worker running?" when empty.
- **Adaptive batch limits**: Current batch size per indexer from Redis, shown as `font-mono` badges (e.g., `safe_events: 5,273`).
- **Job schedule table**: All 16 registered jobs with columns:
  - Job name (`font-mono`)
  - Schedule (e.g., "5s loop", "every 60s", "daily midnight")
  - Queue badge (`bg-primary/10 text-primary rounded` — indexing, processing, cleanup, tokens, analytics)
  - Last Run (relative time from Redis, or "—" if pending)
  - Duration (ms, `font-mono`)
  - Status: OK (`bg-success/10 text-success`), Error (`bg-danger/10 text-danger`), Pending (gray text)
  - Row hover shows error text in `title` attribute

#### Indexer Cursors (auto-refresh 15s)
- Chain head block number displayed above table
- Table rows for SafeEvents, ERC20, ProxyFactory (x N) — each with:
  - Block number (`font-mono`)
  - Behind count (color-coded: `text-success` = 0, `text-warning` = 1-100, `text-danger` = >100)
  - Status label (Synced / Behind / Stalled)
  - Shard ID
- ProxyFactory rows show truncated address prefix

#### Blocks & Reorgs
- 4 stat cards: Total Blocks, Confirmed (`text-success`), Unconfirmed (yellow if > 0), Reorg Window
- Yellow warning banner when unconfirmed blocks exist: "N unconfirmed block(s) starting at block X. These may be affected by a chain reorganization."
- Green message when clean: "No unconfirmed blocks — no pending reorg risk."

#### Database (auto-refresh 30s)
- 2 stat cards: Database Size (formatted bytes e.g., "2.4 GB"), Active Connections
- **Table sizes table**: All DB tables with columns:
  - Table name (`font-mono`)
  - Row count (formatted number)
  - Data size (formatted bytes)
  - Index size (formatted bytes)
  - Total size (`font-medium`, formatted bytes)

#### RPC Endpoints (auto-refresh 30s)
- Table showing all configured RPC endpoints (supports multi-RPC round-robin):
  - Endpoint URL (`font-mono`)
  - Block number
  - Latency (ms, colored: `text-danger` > 2000ms, `text-warning` > 500ms)
  - Chain ID
  - Status: Green dot + "OK" or Red dot + "Error"
  - Row hover shows `clientVersion` or error text in `title`

#### Service Info
- Name, version, L2 mode, reorg blocks (from `GET /about/`)
- Simple key-value grid layout

#### Master Copies
- Table: Address (monospace, click-to-copy), Version, L2 flag (teal dot), Last Indexed Block

#### Deployments
- Grouped by version. Each version shows as a card with contract names listed inline.

All sections have independent loading skeletons and error states with retry buttons.

---

## Auth Flow

1. No key in `localStorage` -> show login page
2. Login page: single input "Admin API Key", [Connect] button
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
│   │   │   ├── Sidebar.tsx      # Nav with error badge
│   │   │   ├── Header.tsx
│   │   │   ├── Shell.tsx
│   │   │   └── CommandPalette.tsx
│   │   ├── contracts/
│   │   │   ├── ContractTable.tsx  # ABI badge column (#id desc)
│   │   │   ├── ContractDialog.tsx # Uses AddressInput
│   │   │   ├── AbiTable.tsx       # Eye icon for JSON viewer
│   │   │   └── AbiDialog.tsx      # Format/Minify, live validation
│   │   ├── tokens/
│   │   │   ├── TokenTable.tsx
│   │   │   ├── TokenBulkActions.tsx
│   │   │   ├── TokenFlagToggle.tsx
│   │   │   └── TokenDialog.tsx    # Add token with AddressInput
│   │   ├── jobs/
│   │   │   ├── IndexingStatus.tsx
│   │   │   ├── ReindexForm.tsx    # Inline success/error feedback
│   │   │   ├── ReprocessForm.tsx
│   │   │   └── OperationLog.tsx
│   │   ├── dashboard/
│   │   │   ├── StatusBanner.tsx
│   │   │   └── SystemOverview.tsx
│   │   └── shared/
│   │       ├── Address.tsx        # Monospace, click-to-copy, tooltip
│   │       ├── AddressInput.tsx   # Real-time validation component
│   │       ├── EmptyState.tsx
│   │       ├── ErrorState.tsx
│   │       ├── StatusDot.tsx
│   │       └── ConfirmDialog.tsx  # Optional typeToConfirm prop
│   ├── pages/
│   │   ├── Dashboard.tsx          # StatusBanner + SystemOverview + RecentErrorsFeed
│   │   ├── Contracts.tsx          # Tabs: Contracts + ABIs
│   │   ├── Tokens.tsx             # Token list + Add Token button
│   │   ├── Jobs.tsx               # Indexing + Reindex + Reprocess
│   │   ├── SafeLookup.tsx         # Address search + status/creation/activity
│   │   ├── SystemInfo.tsx         # 9 sections: API, Worker, Cursors, Blocks, DB, RPC, Service, MC, Deploy
│   │   └── Login.tsx
│   ├── hooks/
│   │   ├── useAuth.ts
│   │   └── useKeyboardShortcuts.ts
│   ├── lib/
│   │   ├── utils.ts              # formatAddress, formatNumber, formatBytes, formatDate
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

---

## API Endpoints Per Page

| Page | Endpoints |
|------|-----------|
| Dashboard | `GET /admin/diagnostics`, `GET /about/ethereum-rpc`, `GET /about/indexing`, `GET /admin/errors` |
| Contracts | `GET /contracts/`, `POST /admin/contracts`, `PUT /admin/contracts/{addr}`, `DELETE /admin/contracts/{addr}`, `GET /admin/contract-abis`, `POST /admin/contract-abis`, `PUT /admin/contract-abis/{id}`, `DELETE /admin/contract-abis/{id}` |
| Tokens | `GET /tokens/`, `POST /admin/tokens`, `PUT /admin/tokens/{addr}` |
| Jobs | `GET /admin/jobs`, `POST /admin/jobs/reindex-safe-events`, `POST /admin/jobs/reindex-erc20`, `POST /admin/jobs/reprocess-safes` |
| Safe Lookup | `GET /admin/safe/{address}` |
| System Info | `GET /about/`, `GET /about/singletons`, `GET /about/deployments`, `GET /admin/indexers`, `GET /admin/worker`, `GET /admin/rpc-health`, `GET /admin/db-stats` |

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

| Phase | Scope | Status |
|-------|-------|--------|
| 1 | Vite setup + Login + Dashboard (status banner + errors feed) | Done |
| 2 | Contracts page (CRUD + ABI viewer) | Done |
| 3 | Tokens page (bulk select + flag toggle + add token + address search) | Done |
| 4 | Jobs page (reindex with inline feedback + reprocess with type-to-confirm) | Done |
| 5 | System Info (9 sections: API, Worker, Cursors, Blocks, DB, RPC, Service, MC, Deploy) | Done |
| 6 | Safe Lookup page (address validation + status/creation/activity) | Done |
| 7 | Sidebar error badge + keyboard shortcuts + polish | Done |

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
