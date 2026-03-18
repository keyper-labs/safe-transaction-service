import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { adminFetch, getChainId } from './client';

export interface Token {
  address: string;
  name: string;
  symbol: string;
  decimals: number;
  logoUri: string | null;
  trusted: boolean;
  spam: boolean;
  eventsBugged: boolean;
}

interface TokenCreatePayload {
  address: string;
  name: string;
  symbol: string;
  decimals?: number;
  logoUri?: string;
  trusted?: boolean;
  spam?: boolean;
}

interface TokenUpdatePayload {
  trusted?: boolean;
  spam?: boolean;
  eventsBugged?: boolean;
}

interface PaginatedResponse<T> {
  count: number;
  next: string | null;
  previous: string | null;
  results: T[];
}

interface TokenQueryParams {
  search?: string;
  trusted?: boolean;
  spam?: boolean;
  limit?: number;
  offset?: number;
}

export function useTokens(params?: TokenQueryParams) {
  const chainId = getChainId();
  const query = new URLSearchParams();
  if (params?.search) query.set('search', params.search);
  if (params?.trusted !== undefined) query.set('trusted', String(params.trusted));
  if (params?.spam !== undefined) query.set('spam', String(params.spam));
  query.set('limit', String(params?.limit ?? 20));
  if (params?.offset) query.set('offset', String(params.offset));
  const qs = query.toString();

  return useQuery({
    queryKey: [chainId, 'tokens', params],
    queryFn: () =>
      adminFetch<PaginatedResponse<Token>>(
        `/api/v1/tokens/${qs ? `?${qs}` : ''}`,
      ),
  });
}

export function useCreateToken() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: (payload: TokenCreatePayload) =>
      adminFetch<void>('/api/v1/admin/tokens', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'tokens'] });
    },
  });
}

export function useUpdateToken() {
  const qc = useQueryClient();
  const chainId = getChainId();
  return useMutation({
    mutationFn: ({ address, ...payload }: TokenUpdatePayload & { address: string }) =>
      adminFetch<void>(`/api/v1/admin/tokens/${address}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: [chainId, 'tokens'] });
    },
  });
}
