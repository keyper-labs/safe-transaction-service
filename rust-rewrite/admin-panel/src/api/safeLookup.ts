import { useQuery } from '@tanstack/react-query'
import { adminFetch, getChainId } from './client'

export interface SafeStatus {
  nonce: number
  threshold: number
  owners: string[]
  modules: string[]
  masterCopy: string
  guard: string | null
  fallbackHandler: string | null
}

export interface SafeCreation {
  created: string
  transactionHash: string | null
  factoryAddress: string | null
  masterCopy: string | null
  setupData: string | null
}

export interface SafeActivity {
  multisigTransactionCount: number
  erc20TransferCount: number
  lastActivity: string | null
}

export interface SafeLookupResponse {
  safe: string
  status: SafeStatus | null
  creation: SafeCreation | null
  activity: SafeActivity
}

export function useSafeLookup(address: string | null) {
  const chainId = getChainId()
  return useQuery({
    queryKey: [chainId, 'safe-lookup', address],
    queryFn: () => adminFetch<SafeLookupResponse>(`/api/v1/admin/safe/${address}`),
    enabled: !!address,
    retry: false,
  })
}
