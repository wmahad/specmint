import type {
  ClientOptions,
  Config as GeneratedConfig,
  FakerOptions,
  Filter as GeneratedFilter,
  MswOptions,
  ReactQueryOptions,
  TsOptions,
  ZodOptions,
} from "./generated/config.ts";

export type { ClientOptions, FakerOptions, MswOptions, ReactQueryOptions, TsOptions, ZodOptions };
export type Filter = Omit<GeneratedFilter, "pattern"> & { pattern: string | RegExp };
export type Config = Omit<GeneratedConfig, "include" | "exclude"> & { include?: Filter[]; exclude?: Filter[] };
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

type ClientValidates<P> = "client" extends keyof P
  ? P["client" & keyof P] extends { validator: "zod" | { request: "zod" } | { params: "zod" } | { response: "zod" } }
    ? true
    : false
  : false;

type NeedsTs<Plugin extends string> =
  `plugin[${Plugin}]: needs the \`ts\` plugin, which is off. Switch on \`ts\`.`;

type ClientNeedsZod =
  "plugin[client]: needs the `zod` plugin, which is off. Switch on `zod`, or set plugins.client.validator to false.";

type NeedsClient<Plugin extends string> =
  `plugin[${Plugin}]: needs the \`client\` plugin, which is off. Switch on \`client\`.`;

type ClientReturnTypeOf<P> = "client" extends keyof P
  ? P["client" & keyof P] extends { returnType: "data" }
    ? "data"
    : "result"
  : "result";

type HookReturnTypeOf<P, Name extends string> = Name extends keyof P
  ? P[Name] extends { returnType: "full" }
    ? "full"
    : "data"
  : "data";

type FullNeedsClientResult<Plugin extends string> =
  `config: plugins.${Plugin}.returnType \`full\` needs the client's whole result, but plugins.client.returnType is \`data\`, which resolves to the body alone. Set plugins.client.returnType to \`full\` or \`plain\`, or plugins.${Plugin}.returnType to \`data\`.`;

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
          : [IsOn<P, "client">, IsOn<P, "ts">] extends [true, false]
            ? NeedsTs<"client">
            : [IsOn<P, "client">, ClientValidates<P>, IsOn<P, "zod">] extends [true, true, false]
              ? ClientNeedsZod
              : [IsOn<P, "reactQuery">, IsOn<P, "ts">] extends [true, false]
                ? NeedsTs<"reactQuery">
                : [IsOn<P, "reactQuery">, IsOn<P, "client">] extends [true, false]
                  ? NeedsClient<"reactQuery">
                  : [IsOn<P, "reactQuery">, HookReturnTypeOf<P, "reactQuery">, ClientReturnTypeOf<P>] extends [true, "full", "data"]
                    ? FullNeedsClientResult<"reactQuery">
                  : never
    : never;

type KnownPlugins = NonNullable<Config["plugins"]>;

type NoUnknownKeys<C> = Record<Exclude<keyof C, keyof GeneratedConfig>, never> &
  (C extends { plugins: infer P } ? { plugins: Record<Exclude<keyof P, keyof KnownPlugins>, never> } : unknown);

type WithDependencyError<C> = [PluginDependencyError<C>] extends [never]
  ? unknown
  : { plugins: { specmintError: PluginDependencyError<C> } };

export function defineConfig<const C extends Config>(config: C & NoUnknownKeys<C> & WithDependencyError<C>): C {
  return config;
}
