import type { MaybeRefOrGetter, Ref } from 'vue';
import { computed, toValue } from 'vue';

const requestParts = ['path', 'query', 'headers', 'cookies', 'body'] as const;

type RequestPart = (typeof requestParts)[number];

export type MaybeReactive<T> = MaybeRefOrGetter<{ [K in keyof T]: K extends RequestPart ? MaybeRefOrGetter<T[K]> : T[K] }>;

export type WithoutRefs<T> = Exclude<T, Ref | (() => unknown)>;

function snapshot(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(snapshot);
  if (typeof value !== 'object' || value === null) return value;
  const prototype: unknown = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) return value;
  return Object.fromEntries(Object.entries(value).map(([key, entry]) => [key, snapshot(entry)]));
}

export function resolveOptions<T extends object>(options: MaybeReactive<T>): T {
  const resolved: Record<string, unknown> = { ...toValue(options) };
  for (const part of requestParts) {
    if (part in resolved) resolved[part] = snapshot(toValue(resolved[part]));
  }
  return resolved as T;
}

export function reactiveOption<T>(value: () => T): T {
  return computed(value) as unknown as T;
}
