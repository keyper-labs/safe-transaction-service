import { useQuery, useMutation } from '@tanstack/react-query';
import { adminFetch, getChainId } from './client';

export interface IndexerStatus {
  name: string;
  currentBlock: number;
  chainHead: number;
  behind: number;
  status: 'synced' | 'behind' | 'stalled';
}

export interface JobsResponse {
  indexers: IndexerStatus[];
  counts: {
    safes: number;
    transactions: number;
    tokens: number;
    contracts: number;
    abis: number;
  };
}

/** Raw API response shape from GET /api/v1/admin/jobs */
interface RawJobsResponse {
  indexing: {
    currentBlockNumber: number | null;
    erc20BlockNumber: number | null;
    erc20Synced: boolean;
    masterCopiesBlockNumber: number | null;
    masterCopiesSynced: boolean;
    synced: boolean;
  };
  tableCounts: {
    safeContracts: number;
    multisigTransactions: number;
    contracts: number;
    contractAbis: number;
    tokens: number;
  };
}

/** Indexer cursors from GET /api/v1/admin/indexers */
interface IndexerCursorRaw {
  name: string;
  indexingType: number;
  blockNumber: number;
  shardId: number;
  behind: number;
}

interface IndexersDetailRaw {
  chainHead: number | null;
  indexingCursors: IndexerCursorRaw[];
}

function classifyStatus(behind: number): 'synced' | 'behind' | 'stalled' {
  if (behind <= 0) return 'synced';
  if (behind > 10_000) return 'stalled';
  return 'behind';
}

function transformJobsResponse(raw: RawJobsResponse, cursors?: IndexersDetailRaw): JobsResponse {
  const head = raw.indexing.currentBlockNumber ?? 0;

  // Use actual cursor data for SafeEvents if available (type 1)
  // Fall back to the synced boolean when cursors aren't loaded yet
  const safeEventsCursor = cursors?.indexingCursors.find((c) => c.indexingType === 1);
  const safeEventsBlock = safeEventsCursor?.blockNumber ?? (raw.indexing.synced ? head : 0);
  const erc20Block = raw.indexing.erc20BlockNumber ?? 0;
  const mcBlock = raw.indexing.masterCopiesBlockNumber ?? 0;

  const indexers: IndexerStatus[] = [
    {
      name: 'SafeEvents',
      currentBlock: safeEventsBlock,
      chainHead: head,
      behind: Math.max(0, head - safeEventsBlock),
      status: raw.indexing.synced ? 'synced' : classifyStatus(head - safeEventsBlock),
    },
    {
      name: 'ERC20',
      currentBlock: erc20Block,
      chainHead: head,
      behind: Math.max(0, head - erc20Block),
      status: raw.indexing.erc20Synced ? 'synced' : classifyStatus(head - erc20Block),
    },
    {
      name: 'MasterCopies',
      currentBlock: mcBlock,
      chainHead: head,
      behind: Math.max(0, head - mcBlock),
      status: raw.indexing.masterCopiesSynced ? 'synced' : classifyStatus(head - mcBlock),
    },
  ];

  return {
    indexers,
    counts: {
      safes: raw.tableCounts.safeContracts,
      transactions: raw.tableCounts.multisigTransactions,
      tokens: raw.tableCounts.tokens,
      contracts: raw.tableCounts.contracts,
      abis: raw.tableCounts.contractAbis,
    },
  };
}

export function useJobs(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'jobs'],
    queryFn: async () => {
      // Fetch both jobs status and indexer cursors in parallel
      // Cursors have the actual SafeEvents block number (missing from jobs response)
      const [raw, cursors] = await Promise.all([
        adminFetch<RawJobsResponse>('/api/v1/admin/jobs'),
        adminFetch<IndexersDetailRaw>('/api/v1/admin/indexers').catch(() => undefined),
      ]);
      return transformJobsResponse(raw, cursors);
    },
    refetchInterval: refetchInterval ?? 10_000,
  });
}

export function useReindexSafeEvents() {
  return useMutation({
    mutationFn: (fromBlock: number) =>
      adminFetch<{ detail: string }>('/api/v1/admin/jobs/reindex-safe-events', {
        method: 'POST',
        body: JSON.stringify({ fromBlock }),
      }),
  });
}

export function useReindexErc20() {
  return useMutation({
    mutationFn: (fromBlock: number) =>
      adminFetch<{ detail: string }>('/api/v1/admin/jobs/reindex-erc20', {
        method: 'POST',
        body: JSON.stringify({ fromBlock }),
      }),
  });
}

export function useReprocessSafes() {
  return useMutation({
    mutationFn: (addresses?: string[]) =>
      adminFetch<{ detail: string }>('/api/v1/admin/jobs/reprocess-safes', {
        method: 'POST',
        body: JSON.stringify({ addresses: addresses ?? [] }),
      }),
  });
}

// Backfill stub EthereumTx rows with full RPC data
export function useBackfillEthereumTx() {
  return useMutation({
    mutationFn: (params?: { batchSize?: number; fromBlock?: number; addresses?: string[] }) =>
      adminFetch<{ detail: string; stubCount: number }>('/api/v1/admin/jobs/backfill-ethereum-tx', {
        method: 'POST',
        body: JSON.stringify(params ?? {}),
      }),
  });
}

// Check chain ID consistency
export function useCheckChainId() {
  return useMutation({
    mutationFn: () =>
      adminFetch<{ configChainId: string; dbChainId: string | null; matches: boolean; detail: string }>('/api/v1/admin/jobs/check-chainid', {
        method: 'POST',
      }),
  });
}

// Check index problems (nonce drift)
export function useCheckIndexProblems() {
  return useMutation({
    mutationFn: (params?: { fix?: boolean; batchSize?: number }) =>
      adminFetch<{ totalSafes: number; safesWithStatus: number; safesWithoutStatus: number; detail: string }>('/api/v1/admin/jobs/check-index-problems', {
        method: 'POST',
        body: JSON.stringify(params ?? {}),
      }),
  });
}

// Get setup service status
export function useSetupStatus() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'setup-status'],
    queryFn: () =>
      adminFetch<{ masterCopies: number; proxyFactories: number; indexingCursors: number; detail: string }>('/api/v1/admin/jobs/setup-status'),
  });
}
