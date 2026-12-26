import type { Auth, AuthResolver, SecurityRequirement } from './types{{ext}}';

const cookieOctets = /^[\x21\x23-\x2B\x2D-\x3A\x3C-\x5B\x5D-\x7E]*$/;

function base64(text: string): string {
  return btoa(Array.from(new TextEncoder().encode(text), (byte) => String.fromCharCode(byte)).join(''));
}

function authorization(auth: Exclude<Auth, { type: 'apiKey' }>, token: string): string {
  if (auth.type !== 'http') return `Bearer ${token}`;
  const scheme = auth.scheme.toLowerCase();
  if (scheme === 'basic') return `Basic ${base64(token)}`;
  if (scheme === 'bearer') return `Bearer ${token}`;
  return `${auth.scheme} ${token}`;
}

function hasCookie(headers: Headers, name: string): boolean {
  return (headers.get('cookie') ?? '').split(';').some((pair) => pair.split('=')[0]?.trim() === name);
}

function place(auth: Auth, token: string, headers: Headers, query: Record<string, unknown>): void {
  if (auth.type !== 'apiKey') {
    if (!headers.has('authorization')) headers.set('authorization', authorization(auth, token));
    return;
  }
  if (auth.in === 'query') {
    if (query[auth.name] === undefined) query[auth.name] = token;
    return;
  }
  if (auth.in === 'cookie') {
    if (hasCookie(headers, auth.name)) return;
    if (!cookieOctets.test(token)) throw new TypeError(`The ${auth.name} API key has characters a cookie cannot carry.`);
    headers.set('cookie', [headers.get('cookie'), `${auth.name}=${token}`].filter(Boolean).join('; '));
    return;
  }
  if (!headers.has(auth.name)) headers.set(auth.name, token);
}

export async function authorize(
  security: SecurityRequirement[] | undefined,
  resolver: AuthResolver | undefined,
  headers: Headers,
  query: unknown,
): Promise<unknown> {
  if (!security?.length || resolver === undefined) return query;
  for (const requirement of security) {
    if (requirement.length === 0) continue;
    const tokens = await Promise.all(requirement.map((auth) => (typeof resolver === 'function' ? resolver(auth) : resolver)));
    if (tokens.some((token) => token === undefined)) continue;
    const params: Record<string, unknown> = { ...(query as Record<string, unknown> | undefined) };
    requirement.forEach((auth, index) => place(auth, tokens[index] as string, headers, params));
    return params;
  }
  return query;
}
