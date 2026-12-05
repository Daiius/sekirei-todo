import { apiClient } from '@/lib/api';
import type { components } from '@/lib/api-schema';

export type Session = components['schemas']['SessionResponse'];

/**
 * server-rs の /api/auth/session を呼んで、現在のリクエストの cookie から
 * session を取得する。未ログインなら null。
 */
export const getSession = async (): Promise<Session | null> => {
  const client = await apiClient();
  const { data } = await client.GET('/api/auth/session');
  return data ?? null;
};
