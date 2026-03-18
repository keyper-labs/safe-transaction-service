const DEFAULT_CHAIN_ID = '146';

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

export function getChainId(): string {
  return import.meta.env.VITE_CHAIN_ID || DEFAULT_CHAIN_ID;
}

export function getApiBaseUrl(): string {
  return localStorage.getItem('admin_api_url') || import.meta.env.VITE_API_URL || '';
}

function getAdminKey(): string | null {
  const chainId = getChainId();
  return localStorage.getItem(`admin_api_key_${chainId}`);
}

export async function adminFetch<T>(
  path: string,
  options?: RequestInit,
): Promise<T> {
  const baseUrl = getApiBaseUrl();
  const key = getAdminKey();
  const res = await fetch(`${baseUrl}${path}`, {
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...(key ? { 'Authorization': `Bearer ${key}` } : {}),
      ...options?.headers,
    },
  });

  if (res.status === 403) {
    const chainId = getChainId();
    localStorage.removeItem(`admin_api_key_${chainId}`);
    window.location.href = '/login';
    throw new ApiError(403, 'Unauthorized');
  }

  if (!res.ok) {
    const body = await res.text();
    throw new ApiError(res.status, body);
  }

  if (res.status === 204 || res.status === 201) {
    // 201 Created and 204 No Content may have empty bodies
    const text = await res.text();
    if (!text) return undefined as T;
    return JSON.parse(text);
  }
  return res.json();
}

// Factory for future multi-chain support
export interface ChainConfig {
  id: string;
  name: string;
  apiUrl: string;
}

export interface ApiClient {
  fetch: <T>(path: string, options?: RequestInit) => Promise<T>;
  chainId: string;
}

export function createApiClient(config: ChainConfig): ApiClient {
  return {
    chainId: config.id,
    async fetch<T>(path: string, options?: RequestInit): Promise<T> {
      const key = localStorage.getItem(`admin_api_key_${config.id}`);
      const res = await fetch(`${config.apiUrl}${path}`, {
        ...options,
        headers: {
          'Content-Type': 'application/json',
          ...(key ? { 'Authorization': `Bearer ${key}` } : {}),
          ...options?.headers,
        },
      });

      if (res.status === 403) {
        localStorage.removeItem(`admin_api_key_${config.id}`);
        window.location.href = '/login';
        throw new ApiError(403, 'Unauthorized');
      }

      if (!res.ok) {
        const body = await res.text();
        throw new ApiError(res.status, body);
      }

      if (res.status === 204 || res.status === 201) {
        const text = await res.text();
        if (!text) return undefined as T;
        return JSON.parse(text);
      }
      return res.json();
    },
  };
}
