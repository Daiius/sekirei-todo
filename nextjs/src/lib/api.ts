import { headers as nextHeaders } from 'next/headers';
import createClient from 'openapi-fetch';

import type { paths } from './api-schema';

const apiUrl = process.env.API_URL ?? '';

/**
 * server-rs への型付きクライアント (サーバ側専用)。
 *
 * 型は server-rs の OpenAPI spec から生成した `api-schema.d.ts` に由来する。
 * spec を更新したら `pnpm gen:api` で作り直す。
 *
 * セッションは server-rs 側 (cookie + DB) にあるので、ブラウザから届いた cookie を
 * リクエストごとにそのまま転送する。
 */
export const apiClient = async () => {
  const cookie = (await nextHeaders()).get('cookie') ?? '';
  return createClient<paths>({
    baseUrl: apiUrl,
    headers: cookie ? { cookie } : {},
    cache: 'no-store',
  });
};
