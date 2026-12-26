import type { Transport } from './types{{ext}}';

export const defaultTransport: Transport = async (resolved) => {
  const request = new Request(resolved.url, {
    ...resolved.options,
    method: resolved.method,
    headers: resolved.headers,
    signal: resolved.signal ?? resolved.options?.signal ?? null,
  });
  const response = await globalThis.fetch(request);
  return { request, response };
};
