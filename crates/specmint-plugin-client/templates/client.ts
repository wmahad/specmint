import { authorize } from './auth{{ext}}';
import { defaultConfig, defaultMediaTypes } from './config{{ext}}';
import { isEncodedBody, resolveMediaType } from './mediaTypes{{ext}}';
import { baseContentType, serializeCookies, serializeHeaders, serializePath, serializeQuery } from './serializers{{ext}}';
import { defaultTransport } from './transport{{ext}}';
import type { ClientConfig, ClientInstance, RequestConfig, UrlConfig } from './types{{ext}}';
import { ResponseError } from './types{{ext}}';

export * from './types{{ext}}';
export type { MediaType, MediaTypeContext, MediaTypes, RequestBody } from './mediaTypes{{ext}}';
export { defaultTransport } from './transport{{ext}}';
export type { BodyEncoding, CookieParamStyle, HeaderParamStyle, PathParamStyle, PathStyle, QueryParamStyle, QueryStyle, Styles } from './serializers{{ext}}';

const emptyStatuses = new Set([204, 205, 304]);

const bodilessMethods = new Set(['GET', 'HEAD']);

const absoluteUrl = /^[a-z][a-z\d+.-]*:/i;

function isConcrete(contentType: string | undefined): boolean {
  return contentType !== undefined && !contentType.includes('*');
}

function requestContentType(contentType: RequestConfig['contentType']): string | undefined {
  return typeof contentType === 'string' ? contentType : contentType?.request;
}

export function createClient(initial: ClientConfig = {}): ClientInstance {
  let current: ClientConfig = { ...initial };

  const serverBase = (server: string | undefined): string => {
    const root = current.baseURL ?? '';
    if (server === undefined) return root;
    return absoluteUrl.test(server) || !absoluteUrl.test(root) ? server : new URL(server, root).href;
  };

  const getUrl = (config: UrlConfig): string => {
    const base = (config.baseURL ?? serverBase(config.serverURL)).replace(/\/+$/, '');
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
    const cookie = serializeCookies(config.cookies, config.styles?.cookie);
    if (cookie) headers.set('cookie', [headers.get('cookie'), cookie].filter(Boolean).join('; '));
    const query = await authorize(config.security, config.auth ?? current.auth, headers, config.query);
    const mediaTypes = { ...defaultMediaTypes, ...current.mediaTypes, ...config.mediaTypes };
    const sendsBody = config.body !== undefined && !bodilessMethods.has(method);
    const named = [requestContentType(config.contentType), headers.get('content-type') ?? undefined];
    const requestType =
      named.find(isConcrete) ??
      named.find((type) => type !== undefined) ??
      (isEncodedBody(config.body) ? undefined : 'application/json');
    if (sendsBody && requestType?.includes('*') && !isEncodedBody(config.body)) {
      throw new TypeError(`Cannot encode the body for ${requestType}, pass a concrete contentType or the body already encoded.`);
    }
    const encoding = { ...config.styles?.encodings?.[baseContentType(requestType) ?? ''], ...config.styles?.body };
    const requestBody = sendsBody
      ? resolveMediaType(mediaTypes, requestType, 'encode')?.encode?.(config.body, {
          contentType: requestType ?? '',
          config,
          mediaTypes,
          encoding,
        })
      : undefined;
    if (requestBody !== undefined && requestType && isConcrete(requestType)) headers.set('content-type', requestType);
    if (requestBody instanceof FormData) headers.delete('content-type');
    const transport = config.transport ?? current.transport ?? defaultTransport;
    const { request, response } = await transport({
      url: getUrl({ ...config, query }),
      method,
      headers: Object.fromEntries(headers),
      body: requestBody,
      signal: config.signal,
      options: { ...current.options, ...config.options },
    });
    const contentType = response.headers.get('content-type') ?? undefined;
    const decoded =
      method === 'HEAD' || emptyStatuses.has(response.status)
        ? undefined
        : await resolveMediaType(mediaTypes, contentType)?.decode?.(response, config.parseJson);
    const body = decoded !== undefined && config.revive ? config.revive(response.status, decoded) : decoded;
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
  const merge = (config: ClientConfig): ClientConfig => ({
    ...current,
    ...config,
    mediaTypes: { ...current.mediaTypes, ...config.mediaTypes },
  });
  client.setConfig = (config) => {
    current = merge(config);
    return { ...current };
  };
  client.getUrl = getUrl;
  client.createClient = (config = {}) => createClient(merge(config));
  return client;
}

export const client: ClientInstance = createClient(defaultConfig);
