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

export function useJobs(refetchInterval?: number) {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'jobs'],
    queryFn: () => adminFetch<JobsResponse>('/api/v1/admin/jobs'),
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
