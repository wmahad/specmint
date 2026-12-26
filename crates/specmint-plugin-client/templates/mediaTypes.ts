import type { BodyEncoding } from './serializers{{ext}}';
import type { RequestConfig } from './types{{ext}}';
import { baseContentType, isJsonMediaType, isStructured, jsonReplacer, toValue } from './serializers{{ext}}';

export type RequestBody = NonNullable<RequestInit['body']>;

export type MediaTypeContext = {
  contentType: string;
  config: RequestConfig;
  mediaTypes: MediaTypes;
  encoding: Record<string, BodyEncoding>;
};

export type MediaType = {
  encode?: (body: unknown, context: MediaTypeContext) => RequestBody | undefined;
  decode?: (response: Response, parseJson?: (text: string) => unknown) => unknown;
};

export type MediaTypes = Record<string, MediaType>;

export function resolveMediaType(
  mediaTypes: MediaTypes,
  contentType: string | null | undefined,
  use: 'encode' | 'decode' = 'decode',
): MediaType | undefined {
  const base = baseContentType(contentType);
  const [type, subtype = ''] = base?.split('/') ?? [];
  const suffix = subtype.includes('+') ? subtype.slice(subtype.lastIndexOf('+')) : undefined;
  const json = isJsonMediaType(base) ? 'application/json' : undefined;
  const keys = base ? [base, suffix ? `${type}/*${suffix}` : undefined, json, `${type}/*`, '*/*'] : ['*/*'];
  for (const key of keys) {
    const mediaType = key ? mediaTypes[key] : undefined;
    if (mediaType?.[use]) return mediaType;
  }
  return undefined;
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

export function partContentType(declared: string | undefined): string | undefined {
  const types = declared?.split(',').map((type) => type.trim()) ?? [];
  const concrete = types.filter((type) => !type.includes('*'));
  return concrete.find(isJsonMediaType) ?? (types.length === 1 ? concrete[0] : undefined);
}

export function encodeAs(value: unknown, contentType: string, context: MediaTypeContext): RequestBody {
  const mediaType = resolveMediaType(context.mediaTypes, contentType, 'encode');
  const encoded = mediaType?.encode?.(value, { ...context, contentType, encoding: {} });
  if (encoded === undefined) throw new TypeError(`Cannot encode the body as ${contentType}.`);
  return encoded;
}

function encodedOnly(body: unknown, { contentType }: MediaTypeContext): RequestBody {
  if (isEncodedBody(body)) return body;
  const mediaType = baseContentType(contentType) ?? '*/*';
  throw new TypeError(
    `Cannot encode the body as ${mediaType}, set mediaTypes['${mediaType}'].encode or pass the body already encoded.`,
  );
}

export const json: MediaType = {
  encode: (body) => (isEncodedBody(body) && typeof body !== 'string' ? body : JSON.stringify(body, jsonReplacer)),
  decode: async (response, parseJson = JSON.parse) => {
    const text = await response.text();
    return text ? parseJson(text) : undefined;
  },
};

async function decodeText(response: Response): Promise<string | undefined> {
  return (await response.text()) || undefined;
}

export const plainText: MediaType = {
  encode: (body, context) => (isStructured(body) || body === null ? encodedOnly(body, context) : toValue(body)),
  decode: decodeText,
};

export const text: MediaType = {
  encode: encodedOnly,
  decode: decodeText,
};

export const binary: MediaType = {
  encode: encodedOnly,
  decode: (response) => response.blob(),
};

export const catchAll: MediaType = {
  encode: encodedOnly,
  decode: async (response, parseJson = JSON.parse) => {
    const body = await response.text();
    if (!body) return undefined;
    try {
      return parseJson(body);
    } catch {
      return body;
    }
  },
};
