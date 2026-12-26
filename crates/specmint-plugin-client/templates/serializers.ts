export type PathStyle = 'simple' | 'label' | 'matrix';

export type QueryStyle = 'form' | 'spaceDelimited' | 'pipeDelimited' | 'deepObject';

export type PathParamStyle = { style?: PathStyle; explode?: boolean };

export type QueryParamStyle = { style?: QueryStyle; explode?: boolean; allowReserved?: boolean };

export type HeaderParamStyle = { explode?: boolean };

export type Styles = {
  path?: Record<string, PathParamStyle>;
  query?: Record<string, QueryParamStyle>;
  header?: Record<string, HeaderParamStyle>;
};

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && !(value instanceof Date);
}

export function notNullish(value: unknown): boolean {
  return value !== undefined && value !== null;
}

export function toValue(value: unknown): string {
  return value instanceof Date ? value.toISOString() : String(value);
}

export function encodeComponent(value: unknown): string {
  return encodeURIComponent(toValue(value));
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
  return url.replace(/\{([^}]+)\}/g, (_match, name: string) =>
    serializePathParam(name, values[name], styles[name]),
  );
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
    if (Array.isArray(value)) {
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
