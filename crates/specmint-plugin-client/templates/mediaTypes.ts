export type MediaType = {
  decode?: (response: Response) => unknown;
};

export type MediaTypes = Record<string, MediaType>;

export function baseContentType(contentType: string | null | undefined): string | undefined {
  const base = contentType?.split(';')[0]?.trim().toLowerCase();
  return base ? base : undefined;
}

export function resolveMediaType(mediaTypes: MediaTypes, contentType: string | null | undefined): MediaType | undefined {
  const base = baseContentType(contentType);
  const [type, subtype = ''] = base?.split('/') ?? [];
  const suffix = subtype.includes('+') ? subtype.slice(subtype.lastIndexOf('+')) : undefined;
  const keys = base ? [base, suffix ? `${type}/*${suffix}` : undefined, `${type}/*`, '*/*'] : ['*/*'];
  for (const key of keys) {
    const mediaType = key ? mediaTypes[key] : undefined;
    if (mediaType?.decode) return mediaType;
  }
  return undefined;
}

const json: MediaType = {
  decode: async (response) => {
    const text = await response.text();
    return text ? JSON.parse(text) : undefined;
  },
};

const text: MediaType = {
  decode: async (response) => (await response.text()) || undefined,
};

const binary: MediaType = {
  decode: (response) => response.blob(),
};

const catchAll: MediaType = {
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
