import { useQuery } from '@tanstack/react-query';
import { adminFetch, getChainId } from './client';

export interface ServiceInfo {
  name: string;
  version: string;
  api_implementation: string;
  secure: boolean;
  settings: {
    ETH_L2_NETWORK: boolean;
    ETH_REORG_BLOCKS: number;
    ETHEREUM_NODE_URL: string;
    ETHEREUM_TRACING_NODE_URL: string | null;
  };
}

export interface Singleton {
  address: string;
  version: string;
  l2: boolean;
  deployer: string;
  lastIndexedBlockNumber: number;
}

export interface DeploymentContract {
  contractName: string;
  address: string;
}

export interface Deployment {
  version: string;
  contracts: DeploymentContract[];
}

export interface RpcInfo {
  blockNumber: number;
  chainId: number;
  syncing: boolean;
  nodeUrl: string;
}

export function useServiceInfo() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'about'],
    queryFn: () => adminFetch<ServiceInfo>('/api/v1/about/'),
  });
}

export function useSingletons() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'singletons'],
    queryFn: () => adminFetch<Singleton[]>('/api/v1/about/singletons'),
  });
}

export function useDeployments() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'deployments'],
    queryFn: () => adminFetch<Deployment[]>('/api/v1/about/deployments'),
  });
}

export interface IndexerCursor {
  name: string;
  indexingType: number;
  blockNumber: number;
  shardId: number;
  behind: number;
}

export interface ProxyFactoryInfo {
  address: string;
  initialBlock: number;
  currentBlock: number | null;
  behind: number;
}

export interface MasterCopyInfo {
  address: string;
  version: string;
  l2: boolean;
  initialBlock: number;
  currentBlock: number | null;
  behind: number;
}

export interface IndexersDetail {
  chainHead: number | null;
  indexingCursors: IndexerCursor[];
  proxyFactories: ProxyFactoryInfo[];
  masterCopies: MasterCopyInfo[];
  blocks: {
    total: number;
    confirmed: number;
    unconfirmed: number;
    earliestUnconfirmed: number | null;
    reorgWindow: number;
  };
}

export function useIndexersDetail(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'indexers-detail'],
    queryFn: () => adminFetch<IndexersDetail>('/api/v1/admin/indexers'),
    refetchInterval: refetchInterval ?? 15_000,
  });
}

export interface JobRun {
  jobName: string;
  schedule: string;
  lastRun: string;
  durationMs: number;
  status: string;
  error: string | null;
}

export interface WorkerHeartbeat {
  shardId: string;
  lastSeen: string | null;
  alive: boolean;
}

export interface AdaptiveLimit {
  indexer: string;
  currentLimit: number | null;
}

export interface ScheduleEntry {
  jobName: string;
  schedule: string;
  queue: string;
  type: string;
}

export interface WorkerStatus {
  schedule: ScheduleEntry[];
  jobs: JobRun[];
  heartbeats: WorkerHeartbeat[];
  adaptiveLimits: AdaptiveLimit[];
}

export interface RecentError {
  jobName: string;
  error: string;
  timestamp: string;
}

export interface RecentErrorsResponse {
  count: number;
  errors: RecentError[];
}

export function useRecentErrors(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'recent-errors'],
    queryFn: () => adminFetch<RecentErrorsResponse>('/api/v1/admin/errors'),
    refetchInterval: refetchInterval ?? 15_000,
  });
}

export function useWorkerStatus(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'worker-status'],
    queryFn: () => adminFetch<WorkerStatus>('/api/v1/admin/worker'),
    refetchInterval: refetchInterval ?? 10_000,
  });
}

export function useRpcInfo() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'ethereum-rpc'],
    queryFn: () => adminFetch<RpcInfo>('/api/v1/about/ethereum-rpc'),
  });
}

export interface RpcEndpointHealth {
  url: string;
  blockNumber: number | null;
  latencyMs: number;
  chainId: number | null;
  clientVersion: string | null;
  error: string | null;
  healthy: boolean;
}

export interface RpcHealthResponse {
  endpoints: RpcEndpointHealth[];
  error?: string;
}

export function useRpcHealth(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'rpc-health'],
    queryFn: () => adminFetch<RpcHealthResponse>('/api/v1/admin/rpc-health'),
    refetchInterval: refetchInterval ?? 30_000,
  });
}

export interface DiagnosticsResponse {
  indexers: {
    name: string;
    currentBlock: number;
    chainHead: number;
    behind: number;
    status: 'synced' | 'behind' | 'stalled';
  }[];
  database: {
    safes: number;
    multisigTransactions: number;
    tokens: number;
    contracts: number;
    contractAbis: number;
  };
}

export interface IndexingStatusResponse {
  currentBlockNumber: number;
  erc20BlockNumber: number;
  erc20Synced: boolean;
  masterCopiesBlockNumber: number;
  masterCopiesSynced: boolean;
  synced: boolean;
}

export function useDiagnostics(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'diagnostics'],
    queryFn: () => adminFetch<DiagnosticsResponse>('/api/v1/admin/diagnostics'),
    refetchInterval: refetchInterval ?? 15_000,
  });
}

export function useIndexingStatus(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'indexing'],
    queryFn: () => adminFetch<IndexingStatusResponse>('/api/v1/about/indexing'),
    refetchInterval: refetchInterval ?? 15_000,
  });
}

// ── Database Stats ──────────────────────────────────────────────────────────

export interface DbTableSize {
  name: string;
  totalBytes: number;
  dataBytes: number;
  indexBytes: number;
  rowCount: number;
}

export interface DbStatsResponse {
  dbSize: number;
  activeConnections: number;
  tables: DbTableSize[];
}

export function useDbStats(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'db-stats'],
    queryFn: () => adminFetch<DbStatsResponse>('/api/v1/admin/db-stats'),
    refetchInterval: refetchInterval ?? 30_000,
  });
}

export function testConnection(): Promise<ServiceInfo> {
  return adminFetch<ServiceInfo>('/api/v1/about/');
}

/**
 * Test connection with explicit URL and key (for login/system page).
 * Does NOT use localStorage — caller provides credentials.
 */
export async function testConnectionWithKey(apiUrl: string, apiKey: string): Promise<ServiceInfo> {
  const res = await fetch(`${apiUrl}/api/v1/admin/diagnostics`, {
    headers: {
      'Content-Type': 'application/json',
      'Authorization': `Bearer ${apiKey}`,
    },
  });

  if (!res.ok) {
    const body = await res.text();
    throw new (await import('./client')).ApiError(res.status, body);
  }

  return res.json();
}
