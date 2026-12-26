import type { RequestConfig } from './types{{ext}}';

export type RequestBody = NonNullable<RequestInit['body']>;

export type MediaTypeContext = {
  contentType: string;
  config: RequestConfig;
};

export type MediaType = {
  encode?: (body: unknown, context: MediaTypeContext) => RequestBody | undefined;
  decode?: (response: Response) => unknown;
};

export type MediaTypes = Record<string, MediaType>;

export function baseContentType(contentType: string | null | undefined): string | undefined {
  const base = contentType?.split(';')[0]?.trim().toLowerCase();
  return base ? base : undefined;
}

export function resolveMediaType(
  mediaTypes: MediaTypes,
  contentType: string | null | undefined,
  use: 'encode' | 'decode' = 'decode',
): MediaType | undefined {
  const base = baseContentType(contentType);
  const [type, subtype = ''] = base?.split('/') ?? [];
  const suffix = subtype.includes('+') ? subtype.slice(subtype.lastIndexOf('+')) : undefined;
  const keys = base ? [base, suffix ? `${type}/*${suffix}` : undefined, `${type}/*`, '*/*'] : ['*/*'];
  for (const key of keys) {
    const mediaType = key ? mediaTypes[key] : undefined;
    if (mediaType?.[use]) return mediaType;
  }
  return undefined;
}

export function isJsonMediaType(contentType: string | null | undefined): boolean {
  const type = baseContentType(contentType) ?? '';
  return type === 'application/json' || type === 'text/json' || type.endsWith('+json');
}

export function isEncodedBody(body: unknown): body is RequestBody {
  return (
    typeof body === 'string' ||
    body instanceof Blob ||
    body instanceof ArrayBuffer ||
    ArrayBuffer.isView(body) ||
    body instanceof FormData ||
    body instanceof URLSearchParams ||
    body instanceof ReadableStream
  );
}

export function jsonReplacer(_key: string, value: unknown): unknown {
  return typeof value === 'bigint' ? value.toString() : value;
}

function encodeOrJson(body: unknown, { contentType }: MediaTypeContext): RequestBody {
  if (isEncodedBody(body)) return body;
  const mediaType = baseContentType(contentType);
  if (mediaType && /[/+](xml|yaml|x-yaml|csv)$/.test(mediaType)) {
    throw new TypeError(
      `Cannot encode the body as ${mediaType}, set mediaTypes['${mediaType}'].encode or pass the body already encoded.`,
    );
  }
  return JSON.stringify(body, jsonReplacer);
}

const json: MediaType = {
  encode: (body) => (isEncodedBody(body) && typeof body !== 'string' ? body : JSON.stringify(body, jsonReplacer)),
  decode: async (response) => {
    const text = await response.text();
    return text ? JSON.parse(text) : undefined;
  },
};

const text: MediaType = {
  encode: encodeOrJson,
  decode: async (response) => (await response.text()) || undefined,
};

const binary: MediaType = {
  encode: encodeOrJson,
  decode: (response) => response.blob(),
};

const catchAll: MediaType = {
  encode: encodeOrJson,
  decode: async (response) => {
    const body = await response.text();
    if (!body) return undefined;
    try {
      return JSON.parse(body);
    } catch {
      return body;
    }
  },
};

export const defaultMediaTypes: MediaTypes = {
  'application/json': json,
  'application/*+json': json,
  'text/json': json,
  'text/*': text,
  'application/xml': text,
  'application/*+xml': text,
  'application/octet-stream': binary,
  'application/pdf': binary,
  'image/*': binary,
  'audio/*': binary,
  'video/*': binary,
  '*/*': catchAll,
};
