import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { adminFetch, getChainId } from './client';

// --- Types ---

export interface Contract {
  address: string;
  name: string;
  displayName: string;
  contractAbi: ContractAbi | null;
  trustedForDelegateCall: boolean;
}

export interface ContractAbi {
  id: number;
  description: string;
  relevance: number;
  abi: unknown[];
}

interface ContractCreatePayload {
  address: string;
  name: string;
  displayName?: string;
  abiId?: number | null;
  trustedForDelegateCall?: boolean;
}

interface ContractUpdatePayload {
  name?: string;
  displayName?: string;
  abiId?: number | null;
  trustedForDelegateCall?: boolean;
}

interface AbiCreatePayload {
  description: string;
  relevance: number;
  abi: unknown[];
}

interface AbiUpdatePayload {
  description?: string;
  relevance?: number;
  abi?: unknown[];
}

interface PaginatedResponse<T> {
  count: number;
  next: string | null;
  previous: string | null;
  results: T[];
}

// --- Query hooks ---

export function useContracts(params?: { search?: string; trusted?: boolean; limit?: number; offset?: number }) {
  const chainId = getChainId();
  const query = new URLSearchParams();
  if (params?.search) query.set('search', params.search);
  if (params?.trusted !== undefined) query.set('trusted', String(params.trusted));
  if (params?.limit) query.set('limit', String(params.limit));
  if (params?.offset) query.set('offset', String(params.offset));
  const qs = query.toString();

  return useQuery({
    queryKey: [chainId, 'contracts', params],
    queryFn: () =>
      adminFetch<PaginatedResponse<Contract>>(
        `/api/v1/contracts/${qs ? `?${qs}` : ''}`,
      ),
  });
}

export function useContractAbis() {
  const chainId = getChainId();
  return useQuery({
    queryKey: [chainId, 'contract-abis'],
    queryFn: () =>
      adminFetch<ContractAbi[]>('/api/v1/admin/contract-abis'),
  });
}

// --- Mutation hooks ---

export function useCreateContract() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: (payload: ContractCreatePayload) =>
      adminFetch<void>('/api/v1/admin/contracts', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contracts'] });
    },
  });
}

export function useUpdateContract() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: ({ address, ...payload }: ContractUpdatePayload & { address: string }) =>
      adminFetch<void>(`/api/v1/admin/contracts/${address}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contracts'] });
    },
  });
}

export function useDeleteContract() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: (address: string) =>
      adminFetch<void>(`/api/v1/admin/contracts/${address}`, {
        method: 'DELETE',
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contracts'] });
    },
  });
}

export function useCreateAbi() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: (payload: AbiCreatePayload) =>
      adminFetch<{ id: number }>('/api/v1/admin/contract-abis', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contract-abis'] });
    },
  });
}

export function useUpdateAbi() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: ({ id, ...payload }: AbiUpdatePayload & { id: number }) =>
      adminFetch<void>(`/api/v1/admin/contract-abis/${id}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contract-abis'] });
    },
  });
}

export function useDeleteAbi() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: (id: number) =>
      adminFetch<void>(`/api/v1/admin/contract-abis/${id}`, {
        method: 'DELETE',
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'contract-abis'] });
    },
  });
}
