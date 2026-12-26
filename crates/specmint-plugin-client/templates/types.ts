import type { MediaTypes, RequestBody } from './mediaTypes{{ext}}';
import type { Styles } from './serializers{{ext}}';
import type { TransportOptions } from './transport{{ext}}';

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

export type TypedHeaders<TName extends string> = Omit<Headers, 'get'> & {
  get(name: TName | (string & {})): string | null;
};

type HeadersOf<THeaders, TStatus> = TStatus extends keyof THeaders
  ? TypedHeaders<keyof THeaders[TStatus] & string>
  : Headers;

type BodyOf<TStatus, TData> = TStatus extends 204 | 205 | '204' | '205' ? undefined : TData;

type SuccessVariant<TStatus, TEntry, TKeys, THeaders> = TEntry extends { contentType: string; data: unknown }
  ? TEntry extends { contentType: infer TContentType; data: infer TData }
    ? {
        status: ToStatusNumber<TStatus, TKeys>;
        data: BodyOf<TStatus, TData>;
        error: undefined;
        contentType: TContentType;
        headers: HeadersOf<THeaders, TStatus>;
        request: Request;
        response: Response;
      }
    : never
  : {
      status: ToStatusNumber<TStatus, TKeys>;
      data: BodyOf<TStatus, TEntry>;
      error: undefined;
      contentType: string | undefined;
      headers: HeadersOf<THeaders, TStatus>;
      request: Request;
      response: Response;
    };

type ErrorVariant<TStatus, TEntry, TKeys, THeaders> = {
  status: ToStatusNumber<TStatus, TKeys>;
  data: undefined;
  error: DataOf<TEntry> | EmptyErrorBody;
  contentType: string | undefined;
  headers: HeadersOf<THeaders, TStatus>;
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

type SuccessResultUnion<TResponses, THeaders> = {
  [TStatus in keyof TResponses]: TStatus extends SuccessKey<TResponses>
    ? SuccessVariant<TStatus, TResponses[TStatus], keyof TResponses, THeaders>
    : never;
}[keyof TResponses];

type ErrorResultUnion<TResponses, THeaders> = {
  [TStatus in keyof TResponses]: TStatus extends SuccessStatusCode
    ? never
    : ErrorVariant<TStatus, TResponses[TStatus], keyof TResponses, THeaders>;
}[keyof TResponses];

type SuccessResult<TResponses, THeaders> = [SuccessKey<TResponses>] extends [never]
  ? UndeclaredSuccess
  : SuccessResultUnion<TResponses, THeaders>;

type InvalidResult<TInvalid> = [TInvalid] extends [never]
  ? never
  : {
      status: number;
      data: undefined;
      error: TInvalid;
      contentType: string | undefined;
      headers: Headers;
      request: Request;
      response: Response;
    };

export type RequestResult<
  TResponses,
  ThrowOnError extends boolean = true,
  THeaders = Record<never, never>,
  TInvalid = never,
> = ThrowOnError extends true
  ? SuccessResult<TResponses, THeaders>
  : SuccessResult<TResponses, THeaders> | ErrorResultUnion<TResponses, THeaders> | InvalidResult<TInvalid>;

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

export type Unwrapped<T, ThrowOnError extends boolean> = ThrowOnError extends true
  ? T extends { data: infer TData }
    ? TData
    : never
  : T;

export type UnwrappedResult<
  TResponses,
  ThrowOnError extends boolean = true,
  THeaders = Record<never, never>,
  TInvalid = never,
> = Unwrapped<RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>, ThrowOnError>;

export function unwrapResult<T extends { data: unknown; error: unknown }, ThrowOnError extends boolean>(
  promise: Promise<T>,
  throwOnError: ThrowOnError,
): Promise<Unwrapped<T, ThrowOnError>> {
  return promise.then((result) => (throwOnError ? result.data : result) as Unwrapped<T, ThrowOnError>);
}

export function resolveThrowOnError<ThrowOnError extends boolean>(
  throwOnError: ThrowOnError | undefined,
  fallback: boolean,
): ThrowOnError {
  return (throwOnError ?? fallback) as ThrowOnError;
}

export type DataShape = { body?: unknown; cookies?: unknown; headers?: unknown; path?: unknown; query?: unknown };

export type ContentType = string | { request?: string };

export type OAuthFlowUrls = { authorizationUrl?: string; tokenUrl?: string; refreshUrl?: string };

export type Auth = { id: string; scopes?: string[] } & (
  | { type: 'apiKey'; name: string; in: 'header' | 'query' | 'cookie' }
  | { type: 'http'; scheme: string }
  | { type: 'oauth2'; flows: Record<string, OAuthFlowUrls> }
  | { type: 'openIdConnect'; url: string }
);

export type SecurityRequirement = Auth[];

export type AuthToken = string | undefined;

export type AuthResolver = AuthToken | ((auth: Auth) => AuthToken | Promise<AuthToken>);

export type ResolvedRequest = {
  url: string;
  method: string;
  headers: Record<string, string>;
  body?: RequestBody | undefined;
  signal?: AbortSignal | undefined;
  options?: TransportOptions | undefined;
};

export type Transport = (request: ResolvedRequest) => Promise<{ request: Request; response: Response }>;

export type ValidationIssue = { message: string; path: PropertyKey[] };

type StandardIssue = {
  readonly message: string;
  readonly path?: ReadonlyArray<PropertyKey | { readonly key: PropertyKey }> | undefined;
};

type StandardResult = { readonly value: unknown; readonly issues?: undefined } | { readonly issues: ReadonlyArray<StandardIssue> };

export type StandardSchema = {
  readonly '~standard': { readonly validate: (value: unknown) => StandardResult | Promise<StandardResult> };
};

export type Validators = {
  body?: StandardSchema | Record<string, StandardSchema> | undefined;
  bodyRequired?: boolean | undefined;
  path?: StandardSchema | undefined;
  query?: StandardSchema | undefined;
  headers?: StandardSchema | undefined;
  cookies?: StandardSchema | undefined;
  responses?: Record<string, StandardSchema | Record<string, StandardSchema>> | undefined;
};

export type ValidationPart = Exclude<keyof Validators, 'bodyRequired' | 'responses'> | 'response';

export type RequestConfig = {
  baseURL?: string;
  serverURL?: string;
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
  options?: TransportOptions | undefined;
  throwOnError?: boolean;
  transport?: Transport;
  mediaTypes?: MediaTypes;
  security?: SecurityRequirement[] | undefined;
  auth?: AuthResolver | undefined;
  revive?: ((status: number, data: unknown) => unknown) | undefined;
  parseJson?: ((text: string) => unknown) | undefined;
  validators?: Validators | undefined;
};

export type Options<TData extends DataShape, ThrowOnError extends boolean = true> = Omit<
  RequestConfig,
  keyof DataShape | 'url' | 'method' | 'serverURL' | 'revive' | 'parseJson'
> &
  TData & {
    client?: ClientInstance;
    throwOnError?: ThrowOnError;
  };

export type ClientConfig = {
  baseURL?: string;
  headers?: HeadersInit;
  options?: TransportOptions;
  throwOnError?: boolean;
  transport?: Transport;
  mediaTypes?: MediaTypes;
  auth?: AuthResolver;
};

export type UrlConfig = Pick<RequestConfig, 'baseURL' | 'serverURL' | 'url' | 'path' | 'query' | 'styles'>;

export type ClientInstance = {
  <TResponses = unknown, ThrowOnError extends boolean = true, THeaders = Record<never, never>, TInvalid = never>(
    config: RequestConfig & { throwOnError?: ThrowOnError },
  ): Promise<RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>>;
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

function issuePath(path: PropertyKey[]): string {
  return path
    .map((key, index) => (typeof key === 'number' ? `[${key}]` : `${index ? '.' : ''}${String(key)}`))
    .join('');
}

export class ValidationError extends Error {
  part: ValidationPart;
  issues: ValidationIssue[];
  value: unknown;
  status: number | undefined;
  request: Request | undefined;
  response: Response | undefined;

  constructor(config: {
    part: ValidationPart;
    issues: ValidationIssue[];
    value: unknown;
    target: string;
    status?: number | undefined;
    request?: Request | undefined;
    response?: Response | undefined;
  }) {
    const subject = config.part === 'response' ? `The ${config.status} response of ${config.target}` : `The ${config.part} of ${config.target}`;
    const issues = config.issues.map((issue) => (issue.path.length ? `${issuePath(issue.path)}: ${issue.message}` : issue.message));
    super(`${subject} is invalid: ${issues.join('; ')}`);
    this.name = 'ValidationError';
    this.part = config.part;
    this.issues = config.issues;
    this.value = config.value;
    this.status = config.status;
    this.request = config.request;
    this.response = config.response;
  }

  static is(error: unknown): error is ValidationError {
    return error instanceof Error && error.name === 'ValidationError';
  }
}

export function isValidationError(error: unknown): error is ValidationError {
  return ValidationError.is(error);
}
