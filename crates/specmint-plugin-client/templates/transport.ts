import type { Transport } from './types{{ext}}';

export type TransportOptions = RequestInit;

export const defaultTransport: Transport = async (resolved) => {
  const init: RequestInit & { duplex?: 'half' } = {
    ...resolved.options,
    method: resolved.method,
    headers: resolved.headers,
    body: resolved.body ?? null,
    signal: resolved.signal ?? resolved.options?.signal ?? null,
  };
  if (resolved.body instanceof ReadableStream) init.duplex = 'half';
  const request = new Request(resolved.url, init);
  const response = await globalThis.fetch(request);
  return { request, response };
};
