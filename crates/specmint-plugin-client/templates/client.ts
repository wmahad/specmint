import { defaultConfig } from './config.ts';
import { defaultMediaTypes, resolveMediaType } from './mediaTypes.ts';
import { serializeHeaders, serializePath, serializeQuery } from './serializers.ts';
import type { ClientConfig, ClientInstance, RequestConfig, Transport, UrlConfig } from './types.ts';
import { ResponseError } from './types.ts';

export * from './types.ts';
export type { MediaType, MediaTypes } from './mediaTypes.ts';
export type { HeaderParamStyle, PathParamStyle, PathStyle, QueryParamStyle, QueryStyle, Styles } from './serializers.ts';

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

const emptyStatuses = new Set([204, 205, 304]);

export function createClient(initial: ClientConfig = {}): ClientInstance {
  let current: ClientConfig = { ...initial };

  const getUrl = (config: UrlConfig): string => {
    const base = (config.baseURL ?? current.baseURL ?? '').replace(/\/+$/, '');
    const path = serializePath(config.url ?? '', config.path, config.styles?.path);
    const query = serializeQuery(config.query, config.styles?.query);
    return `${base}${path}${query ? `?${query}` : ''}`;
  };

  const send = async (config: RequestConfig) => {
    const method = config.method ?? 'GET';
    const headers = new Headers(current.headers);
    for (const [key, value] of Object.entries(serializeHeaders(config.headers, config.styles?.header))) {
      headers.set(key, value);
    }
    const transport = config.transport ?? current.transport ?? defaultTransport;
    const { request, response } = await transport({
      url: getUrl(config),
      method,
      headers: Object.fromEntries(headers),
      signal: config.signal,
      options: { ...current.options, ...config.options },
    });
    const contentType = response.headers.get('content-type') ?? undefined;
    const mediaTypes = { ...defaultMediaTypes, ...current.mediaTypes, ...config.mediaTypes };
    const body =
      method === 'HEAD' || emptyStatuses.has(response.status)
        ? undefined
        : await resolveMediaType(mediaTypes, contentType)?.decode?.(response);
    const shared = { status: response.status, contentType, headers: response.headers, request, response };
    if (response.ok) return { ...shared, data: body, error: undefined };
    const error = body ?? { status: response.status, statusText: response.statusText };
    if (config.throwOnError ?? current.throwOnError ?? true) {
      throw new ResponseError({ ...shared, data: error, statusText: response.statusText });
    }
    return { ...shared, data: undefined, error };
  };

  const client = send as ClientInstance;
  client.getConfig = () => ({ ...current });
  client.setConfig = (config) => {
    current = { ...current, ...config };
    return { ...current };
  };
  client.getUrl = getUrl;
  client.createClient = (config = {}) => createClient({ ...current, ...config });
  return client;
}

export const client: ClientInstance = createClient(defaultConfig);
