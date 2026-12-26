import axios from 'axios';
import type { AxiosInstance, AxiosRequestConfig, AxiosResponse } from 'axios';
import type { ResolvedRequest, Transport } from './types{{ext}}';

export type TransportOptions = AxiosRequestConfig;

const emptyStatuses = new Set([204, 205, 304]);

function contentTypeOf(headers: Record<string, string>): string | undefined {
  return Object.entries(headers).find(([name]) => name.toLowerCase() === 'content-type')?.[1];
}

function contentTypeOfBody(body: ResolvedRequest['body']): string | false | undefined {
  if (body instanceof FormData) return undefined;
  if (body instanceof URLSearchParams) return 'application/x-www-form-urlencoded;charset=UTF-8';
  return (body instanceof Blob && body.type) || false;
}

function toData(body: ResolvedRequest['body'], contentType: string | undefined): unknown {
  if (ArrayBuffer.isView(body)) return body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength);
  if (body instanceof Blob && contentType && body.type !== contentType) return new Blob([body], { type: contentType });
  if (body instanceof URLSearchParams) return body.toString();
  return body;
}

function toHeaders(raw: AxiosResponse['headers']): Headers {
  const headers = new Headers();
  for (const [name, value] of Object.entries(raw ?? {})) {
    if (value === undefined || value === null) continue;
    for (const item of Array.isArray(value) ? value : [value]) headers.append(name, String(item));
  }
  return headers;
}

function requestUrl(instance: AxiosInstance, { url, options }: ResolvedRequest): string {
  const location = (globalThis as { location?: { href: string } }).location;
  return new URL(instance.getUri({ ...options, url }), location?.href).href;
}

export function createAxiosTransport(instance: AxiosInstance): Transport {
  return async (resolved) => {
    const { body } = resolved;
    const signal = resolved.signal ?? resolved.options?.signal;
    const contentType = contentTypeOf(resolved.headers);
    const headers: Record<string, string | false> = { ...resolved.headers };
    const implied = contentType === undefined ? contentTypeOfBody(body) : undefined;
    if (implied !== undefined) headers['content-type'] = implied;
    const init: RequestInit = { method: resolved.method, headers: resolved.headers, signal: signal instanceof AbortSignal ? signal : null };
    if (!(body instanceof ReadableStream)) init.body = body ?? null;
    const request = new Request(requestUrl(instance, resolved), init);
    const config: AxiosRequestConfig = {
      ...resolved.options,
      url: resolved.url,
      method: resolved.method,
      headers,
      data: toData(body, contentType),
      transformRequest: (data: unknown) => data,
      transformResponse: (data: unknown) => data,
      responseType: 'arraybuffer',
      validateStatus: () => true,
    };
    if (signal) config.signal = signal;
    if (body instanceof ReadableStream && !config.adapter) config.adapter = 'fetch';
    const sent = await instance.request<ArrayBuffer | null>(config).catch((error: unknown) => {
      throw signal instanceof AbortSignal && signal.aborted && axios.isCancel(error) ? signal.reason : error;
    });
    const { status, statusText, data } = sent;
    const empty = emptyStatuses.has(status) || !data || data.byteLength === 0;
    const response = new Response(empty ? null : data, { status, statusText, headers: toHeaders(sent.headers) });
    return { request, response };
  };
}

let instance: AxiosInstance | undefined;

export function getAxiosInstance(): AxiosInstance {
  return (instance ??= axios.create());
}

export const defaultTransport: Transport = (resolved) => createAxiosTransport(getAxiosInstance())(resolved);
