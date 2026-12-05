import type {
  Config as JsonConfig,
  FakerOptions,
  Filter as JsonFilter,
  FilterKind,
  MswOptions,
  TsOptions,
  ZodOptions,
} from "./generated/config.ts";

export type { FakerOptions, FilterKind, JsonConfig, JsonFilter, MswOptions, TsOptions, ZodOptions };
export type Filter = Omit<JsonFilter, "pattern"> & { pattern: string | RegExp };
export type Config = Omit<JsonConfig, "include" | "exclude"> & { include?: Filter[]; exclude?: Filter[] };
export type SpecmintConfig = Config;

type PluginsOf<C> = C extends { plugins?: infer P } ? NonNullable<P> : {};

type IsOn<P, Name extends string> = Name extends keyof P
  ? P[Name] extends false | undefined
    ? false
    : true
  : false;

type MswParserOf<P> = "msw" extends keyof P
  ? P["msw" & keyof P] extends { parser: "faker" }
    ? "faker"
    : "data"
  : "data";

type NeedsTs<Plugin extends string> =
  `plugin[${Plugin}]: needs the \`ts\` plugin, which is off. Switch on \`ts\`.`;

type MswNeedsFaker =
  'plugin[msw]: needs the `faker` plugin, which is off. Switch on `faker`, or set plugins.msw.parser to "data".';

export type PluginDependencyError<C> =
  PluginsOf<C> extends infer P
    ? [IsOn<P, "faker">, IsOn<P, "ts">] extends [true, false]
      ? NeedsTs<"faker">
      : [IsOn<P, "msw">, IsOn<P, "ts">] extends [true, false]
        ? NeedsTs<"msw">
        : [IsOn<P, "msw">, MswParserOf<P>, IsOn<P, "faker">] extends [true, "faker", false]
          ? MswNeedsFaker
          : never
    : never;

type KnownPlugins = NonNullable<Config["plugins"]>;

type NoUnknownKeys<C> = Record<Exclude<keyof C, keyof JsonConfig>, never> &
  (C extends { plugins: infer P } ? { plugins: Record<Exclude<keyof P, keyof KnownPlugins>, never> } : unknown);

type WithDependencyError<C> = [PluginDependencyError<C>] extends [never]
  ? unknown
  : { plugins: { specmintError: PluginDependencyError<C> } };

export function defineConfig<const C extends Config>(config: C & NoUnknownKeys<C> & WithDependencyError<C>): C {
  return config;
}
