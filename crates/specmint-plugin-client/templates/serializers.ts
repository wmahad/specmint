export type PathStyle = 'simple' | 'label' | 'matrix';

export type QueryStyle = 'form' | 'spaceDelimited' | 'pipeDelimited' | 'deepObject';

export type PathParamStyle = { style?: PathStyle; explode?: boolean; contentType?: string };

export type QueryParamStyle = { style?: QueryStyle; explode?: boolean; allowReserved?: boolean; contentType?: string };

export type HeaderParamStyle = { explode?: boolean; contentType?: string };

export type CookieParamStyle = { explode?: boolean; contentType?: string };

export type BodyEncoding = { style?: QueryStyle; explode?: boolean; allowReserved?: boolean; contentType?: string };

export type Styles = {
  path?: Record<string, PathParamStyle>;
  query?: Record<string, QueryParamStyle>;
  header?: Record<string, HeaderParamStyle>;
  cookie?: Record<string, CookieParamStyle>;
  body?: Record<string, BodyEncoding>;
  encodings?: Record<string, Record<string, BodyEncoding>>;
};

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && !(value instanceof Date);
}

export function notNullish(value: unknown): boolean {
  return value !== undefined && value !== null;
}

export function toValue(value: unknown): string {
  if (value instanceof Date) return value.toISOString();
  return isStructured(value) ? JSON.stringify(value, jsonReplacer) : String(value);
}

export function encodeComponent(value: unknown): string {
  return encodeURIComponent(toValue(value));
}

export function baseContentType(contentType: string | null | undefined): string | undefined {
  const base = contentType?.split(';')[0]?.trim().toLowerCase();
  return base ? base : undefined;
}

export function isJsonMediaType(contentType: string | null | undefined): boolean {
  const type = baseContentType(contentType) ?? '';
  return type === 'application/json' || type === 'text/json' || type.endsWith('+json');
}

export function isBinaryData(value: unknown): boolean {
  return value instanceof Blob || value instanceof ArrayBuffer || ArrayBuffer.isView(value);
}

export function jsonReplacer(key: string, value: unknown): unknown {
  if (isBinaryData(value)) throw new TypeError(`Cannot send ${key || 'the body'} as JSON, it is binary data.`);
  if (typeof value !== 'bigint') return value;
  const rawJSON = (JSON as { rawJSON?: (text: string) => unknown }).rawJSON;
  return rawJSON ? rawJSON(value.toString()) : value.toString();
}

export function isStructured(value: unknown): boolean {
  return typeof value === 'object' && value !== null && !(value instanceof Date);
}

function toAsciiJson(value: unknown): string {
  return JSON.stringify(value).replace(/[\u007f-\uffff]/g, (char) => `\\u${char.charCodeAt(0).toString(16).padStart(4, '0')}`);
}

function isEmptyValue(value: unknown): boolean {
  if (!notNullish(value) || value === '') return true;
  if (Array.isArray(value)) return !value.some(notNullish);
  return isRecord(value) && entriesOf(value).length === 0;
}

function encodeReserved(value: unknown): string {
  return encodeURI(toValue(value))
    .replace(/%25([0-9A-Fa-f]{2})/g, '%$1')
    .replace(/[#&+]/g, encodeURIComponent);
}

function entriesOf(value: Record<string, unknown>): Array<[string, unknown]> {
  return Object.entries(value).filter(([, item]) => notNullish(item));
}

export function serializePathParam(name: string, value: unknown, options: PathParamStyle = {}): string {
  if (!notNullish(value)) return '';
  if (isJsonMediaType(options.contentType)) return encodeComponent(JSON.stringify(value));
  const style = options.style ?? 'simple';
  const explode = options.explode ?? false;
  const prefix = style === 'label' ? '.' : style === 'matrix' ? ';' : '';
  if (Array.isArray(value)) {
    const items = value.filter(notNullish).map(encodeComponent);
    if (style === 'matrix') {
      return explode ? items.map((item) => `;${name}=${item}`).join('') : `;${name}=${items.join(',')}`;
    }
    return prefix + items.join(explode && style === 'label' ? '.' : ',');
  }
  if (isRecord(value)) {
    const entries = entriesOf(value);
    if (explode) {
      const separator = style === 'simple' ? ',' : prefix;
      return prefix + entries.map(([key, item]) => `${encodeComponent(key)}=${encodeComponent(item)}`).join(separator);
    }
    const flat = entries.flatMap(([key, item]) => [encodeComponent(key), encodeComponent(item)]).join(',');
    return style === 'matrix' ? `;${name}=${flat}` : prefix + flat;
  }
  return style === 'matrix' ? `;${name}=${encodeComponent(value)}` : prefix + encodeComponent(value);
}

export function serializePath(url: string, path: unknown, styles: Record<string, PathParamStyle> = {}): string {
  const values = isRecord(path) ? path : {};
  return url
    .split('/')
    .map((segment) => {
      const names: Array<string> = [];
      const serialized = segment.replace(/\{([^{}]+)\}/g, (_match, name: string) => {
        names.push(name);
        const value = values[name];
        const options = styles[name];
        if (!isJsonMediaType(options?.contentType) && isEmptyValue(value)) {
          throw new TypeError(`Missing path parameter ${name}.`);
        }
        const result = serializePathParam(name, value, options);
        if (result === '') throw new TypeError(`Missing path parameter ${name}.`);
        return result;
      });
      if (names.length > 0 && (serialized === '.' || serialized === '..')) {
        throw new TypeError(`Path parameter ${names.join(', ')} cannot be a dot segment.`);
      }
      return serialized;
    })
    .join('/');
}

const queryDelimiters: Record<QueryStyle, string> = {
  form: ',',
  spaceDelimited: '%20',
  pipeDelimited: '%7C',
  deepObject: ',',
};

function serializeDeepObject(key: string, value: unknown, encode: (value: unknown) => string): Array<string> {
  if (!notNullish(value)) return [];
  if (Array.isArray(value)) {
    return value.flatMap((item, index) => serializeDeepObject(`${key}[${index}]`, item, encode));
  }
  if (isRecord(value)) {
    return entriesOf(value).flatMap(([prop, item]) => serializeDeepObject(`${key}[${prop}]`, item, encode));
  }
  return [`${encode(key)}=${encode(value)}`];
}

export function serializeQueryParam(key: string, value: unknown, options: QueryParamStyle = {}): Array<string> {
  if (!notNullish(value)) return [];
  if (isJsonMediaType(options.contentType)) return [`${encodeComponent(key)}=${encodeComponent(JSON.stringify(value, jsonReplacer))}`];
  const style = options.style ?? 'form';
  const explode = options.explode ?? (style === 'form' || style === 'deepObject');
  const encode = options.allowReserved ? encodeReserved : encodeComponent;
  if (style === 'deepObject' && (isRecord(value) || (Array.isArray(value) && value.some(isRecord)))) {
    return serializeDeepObject(key, value, encode);
  }
  if (Array.isArray(value)) {
    const items = value.filter(notNullish);
    if (explode) return items.map((item) => `${encode(key)}=${encode(item)}`);
    return [`${encode(key)}=${items.map(encode).join(queryDelimiters[style])}`];
  }
  if (isRecord(value)) {
    const entries = entriesOf(value);
    if (explode) return entries.map(([prop, item]) => `${encode(prop)}=${encode(item)}`);
    return [`${encode(key)}=${entries.flatMap(([prop, item]) => [prop, item]).map(encode).join(queryDelimiters[style])}`];
  }
  return [`${encode(key)}=${encode(value)}`];
}

export function serializeQuery(query: unknown, styles: Record<string, QueryParamStyle> = {}): string {
  if (!isRecord(query)) return '';
  return Object.entries(query)
    .flatMap(([key, value]) => serializeQueryParam(key, value, styles[key]))
    .join('&');
}

export function serializeHeaders(headers: unknown, styles: Record<string, HeaderParamStyle> = {}): Record<string, string> {
  const serialized: Record<string, string> = {};
  if (!isRecord(headers)) return serialized;
  for (const [key, value] of Object.entries(headers)) {
    if (!notNullish(value)) continue;
    if (isJsonMediaType(styles[key]?.contentType)) {
      serialized[key] = toAsciiJson(value);
    } else if (Array.isArray(value)) {
      serialized[key] = value.filter(notNullish).map(toValue).join(',');
    } else if (isRecord(value)) {
      const entries = entriesOf(value);
      serialized[key] = styles[key]?.explode
        ? entries.map(([prop, item]) => `${prop}=${toValue(item)}`).join(',')
        : entries.flatMap(([prop, item]) => [prop, toValue(item)]).join(',');
    } else {
      serialized[key] = toValue(value);
    }
  }
  return serialized;
}

function serializeCookie(name: string, value: unknown, options: CookieParamStyle): string {
  if (isJsonMediaType(options.contentType)) return `${name}=${encodeComponent(JSON.stringify(value))}`;
  const explode = options.explode ?? true;
  if (Array.isArray(value)) {
    const items = value.filter(notNullish).map(encodeComponent);
    return explode ? items.map((item) => `${name}=${item}`).join('; ') : `${name}=${items.join(',')}`;
  }
  if (isRecord(value)) {
    const entries = entriesOf(value);
    if (explode) return entries.map(([key, item]) => `${encodeComponent(key)}=${encodeComponent(item)}`).join('; ');
    return `${name}=${entries.flatMap(([key, item]) => [key, item]).map(encodeComponent).join(',')}`;
  }
  return `${name}=${encodeComponent(value)}`;
}

export function serializeCookies(cookies: unknown, styles: Record<string, CookieParamStyle> = {}): string {
  if (!isRecord(cookies)) return '';
  return Object.entries(cookies)
    .filter(([, value]) => notNullish(value))
    .map(([name, value]) => serializeCookie(name, value, styles[name] ?? {}))
    .filter(Boolean)
    .join('; ');
}
