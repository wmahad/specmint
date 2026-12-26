import type { MediaTypes, RequestBody } from './mediaTypes{{ext}}';
import type { Styles } from './serializers{{ext}}';

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE' | 'HEAD' | 'OPTIONS' | 'TRACE';

export type SuccessStatusCode = `2${string}`;

type SuccessKey<TResponses> = [Extract<keyof TResponses, SuccessStatusCode>] extends [never]
  ? Extract<keyof TResponses, 'default'>
  : Extract<keyof TResponses, SuccessStatusCode>;

export type SuccessOf<TResponses> = TResponses[SuccessKey<TResponses>];

export type ErrorOf<TResponses> = TResponses[Exclude<keyof TResponses, SuccessStatusCode>];

type Digit = '0' | '1' | '2' | '3' | '4' | '5' | '6' | '7' | '8' | '9';

type ToNumber<T> = T extends `${infer TNumber extends number}` ? TNumber : never;

export type ToStatusNumber<TStatus, TKeys = never> = TStatus extends `${infer TNumber extends number}`
  ? TNumber
  : TStatus extends `${infer TFirst extends '1' | '2' | '3' | '4' | '5'}xx`
    ? Exclude<ToNumber<`${TFirst}${Digit}${Digit}`>, ToNumber<TKeys>>
    : number;

export type EmptyErrorBody = { status: number; statusText: string };

export type DataOf<T> = T extends { contentType: string; data: infer TData } ? TData : T;

type SuccessVariant<TStatus, TEntry, TKeys> = TEntry extends { contentType: string; data: unknown }
  ? TEntry extends { contentType: infer TContentType; data: infer TData }
    ? {
        status: ToStatusNumber<TStatus, TKeys>;
        data: TData;
        error: undefined;
        contentType: TContentType;
        headers: Headers;
        request: Request;
        response: Response;
      }
    : never
  : {
      status: ToStatusNumber<TStatus, TKeys>;
      data: TEntry;
      error: undefined;
      contentType: string | undefined;
      headers: Headers;
      request: Request;
      response: Response;
    };

type ErrorVariant<TStatus, TEntry, TKeys> = {
  status: ToStatusNumber<TStatus, TKeys>;
  data: undefined;
  error: DataOf<TEntry> | EmptyErrorBody;
  contentType: string | undefined;
  headers: Headers;
  request: Request;
  response: Response;
};

type UndeclaredSuccess = {
  status: number;
  data: unknown;
  error: undefined;
  contentType: string | undefined;
  headers: Headers;
  request: Request;
  response: Response;
};

type SuccessResultUnion<TResponses> = {
  [TStatus in keyof TResponses]: TStatus extends SuccessKey<TResponses>
    ? SuccessVariant<TStatus, TResponses[TStatus], keyof TResponses>
    : never;
}[keyof TResponses];

type ErrorResultUnion<TResponses> = {
  [TStatus in keyof TResponses]: TStatus extends SuccessStatusCode
    ? never
    : ErrorVariant<TStatus, TResponses[TStatus], keyof TResponses>;
}[keyof TResponses];

type SuccessResult<TResponses> = [SuccessKey<TResponses>] extends [never]
  ? UndeclaredSuccess
  : SuccessResultUnion<TResponses>;

export type RequestResult<TResponses, ThrowOnError extends boolean = true> = ThrowOnError extends true
  ? SuccessResult<TResponses>
  : SuccessResult<TResponses> | ErrorResultUnion<TResponses>;

export type Unwrappable<T extends { data: unknown; error: unknown }> = Promise<T> & {
  unwrap: () => Promise<Extract<T, { error: undefined }>['data']>;
};

export function withUnwrap<T extends { data: unknown; error: unknown }>(promise: Promise<T>): Unwrappable<T> {
  const unwrappable = promise as Unwrappable<T>;
  unwrappable.unwrap = () =>
    promise.then((result) => {
      if (result.error !== undefined) throw result.error;
      return result.data as Extract<T, { error: undefined }>['data'];
    });
  return unwrappable;
}

export function resolveThrowOnError<ThrowOnError extends boolean>(
  throwOnError: ThrowOnError | undefined,
  fallback: boolean,
): ThrowOnError {
  return (throwOnError ?? fallback) as ThrowOnError;
}

export type DataShape = { body?: unknown; cookies?: unknown; headers?: unknown; path?: unknown; query?: unknown };

export type ContentType = string | { request?: string };

export type ResolvedRequest = {
  url: string;
  method: string;
  headers: Record<string, string>;
  body?: RequestBody | undefined;
  signal?: AbortSignal | undefined;
  options?: RequestInit | undefined;
};

export type Transport = (request: ResolvedRequest) => Promise<{ request: Request; response: Response }>;

export type RequestConfig = {
  baseURL?: string;
  url?: string;
  method?: HttpMethod;
  path?: unknown;
  query?: unknown;
  headers?: unknown;
  cookies?: unknown;
  body?: unknown;
  contentType?: ContentType | undefined;
  styles?: Styles | undefined;
  signal?: AbortSignal | undefined;
  options?: RequestInit | undefined;
  throwOnError?: boolean;
  transport?: Transport;
  mediaTypes?: MediaTypes;
};

export type Options<TData extends DataShape, ThrowOnError extends boolean = true> = Omit<
  RequestConfig,
  keyof DataShape | 'url' | 'method'
> &
  TData & {
    client?: ClientInstance;
    throwOnError?: ThrowOnError;
  };

export type ClientConfig = {
  baseURL?: string;
  headers?: HeadersInit;
  options?: RequestInit;
  throwOnError?: boolean;
  transport?: Transport;
  mediaTypes?: MediaTypes;
};

export type UrlConfig = Pick<RequestConfig, 'baseURL' | 'url' | 'path' | 'query' | 'styles'>;

export type ClientInstance = {
  <TResponses = unknown, ThrowOnError extends boolean = true>(
    config: RequestConfig & { throwOnError?: ThrowOnError },
  ): Promise<RequestResult<TResponses, ThrowOnError>>;
  getConfig: () => ClientConfig;
  setConfig: (config: ClientConfig) => ClientConfig;
  getUrl: (config: UrlConfig) => string;
  createClient: (config?: ClientConfig) => ClientInstance;
};

export class ResponseError<TError = unknown> extends Error {
  data: TError;
  status: number;
  statusText: string;
  contentType: string | undefined;
  headers: Headers;
  request: Request;
  response: Response;

  constructor(config: {
    data: TError;
    status: number;
    statusText: string;
    contentType?: string | undefined;
    headers: Headers;
    request: Request;
    response: Response;
  }) {
    const url = config.request.url.split(/[?#]/)[0];
    const statusText = config.statusText.trim();
    super(`${config.request.method} ${url} failed with status ${config.status}${statusText ? ` ${statusText}` : ''}`);
    this.name = 'ResponseError';
    this.data = config.data;
    this.status = config.status;
    this.statusText = config.statusText;
    this.contentType = config.contentType;
    this.headers = config.headers;
    this.request = config.request;
    this.response = config.response;
  }

  static is(error: unknown): error is ResponseError {
    return error instanceof Error && error.name === 'ResponseError';
  }
}

type ErrorStatus<TResponses> = Exclude<keyof TResponses, SuccessStatusCode>;

export type ResponseErrorOf<TResponses> = [ErrorStatus<TResponses>] extends [never]
  ? ResponseError
  : {
      [TStatus in ErrorStatus<TResponses>]: ResponseError<DataOf<TResponses[TStatus]>> & {
        status: ToStatusNumber<TStatus, keyof TResponses>;
      };
    }[ErrorStatus<TResponses>];

export function isResponseError<TResponses = unknown>(error: unknown): error is ResponseErrorOf<TResponses> {
  return ResponseError.is(error);
}
