import type { MediaType, MediaTypes } from './mediaTypes{{ext}}';
import type { DataShape, Options, RequestResult, StandardSchema } from './types{{ext}}';
import { ValidationError } from './types{{ext}}';

export type ServerSentEvent<TData = unknown> = { data: TData; event: string; id?: string; retry?: number };

export type TypedEvent<TEvent> = TEvent extends unknown
  ? TEvent & Omit<Pick<ServerSentEvent, 'id' | 'retry'>, keyof TEvent>
  : never;

export type StreamOptions<TData extends DataShape, ThrowOnError extends boolean = true> = Options<TData, ThrowOnError> & {
  terminator?: string;
};

type Items<TItem> = AsyncGenerator<TItem, void, undefined>;

type WithStream<TResult, TItem> = TResult extends { error: undefined }
  ? Omit<TResult, 'data'> & { data: Items<TItem>; stream: Items<TItem> }
  : TResult & { stream: undefined };

export type StreamResult<
  TItem,
  TResponses,
  ThrowOnError extends boolean = true,
  THeaders = Record<never, never>,
  TInvalid = never,
> = ThrowOnError extends true
  ? WithStream<RequestResult<TResponses, true, THeaders, TInvalid>, TItem>
  : WithStream<RequestResult<TResponses, false, THeaders, TInvalid>, TItem>;

type DataFormat = 'json' | 'text' | 'auto';

export type StreamSettings = {
  signal?: AbortSignal | undefined;
  parseJson?: (text: string) => unknown;
  revive?: (item: unknown) => unknown;
  schema?: StandardSchema;
} & (
  | { format: 'jsonLines' }
  | { format: 'events'; typed: 'event' | 'data'; data: DataFormat | Record<string, DataFormat>; terminator?: string | undefined }
);

const rawBody: MediaType = {
  decode: async (response) => (response.ok ? response.body : await response.text()) || undefined,
};

export const streamMediaTypes: MediaTypes = {
  'text/event-stream': rawBody,
  'application/x-ndjson': rawBody,
  'application/jsonl': rawBody,
};

export const uncheckedBody: StandardSchema = { '~standard': { validate: (value) => ({ value }) } };

async function* readText(body: ReadableStream<Uint8Array>, signal: AbortSignal | undefined): Items<string> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  const cancel = () => void reader.cancel(signal?.reason).catch(() => undefined);
  signal?.addEventListener('abort', cancel, { once: true });
  try {
    while (true) {
      signal?.throwIfAborted();
      const { done, value } = await reader.read();
      signal?.throwIfAborted();
      const text = done ? decoder.decode() : decoder.decode(value, { stream: true });
      if (text) yield text;
      if (done) return;
    }
  } finally {
    signal?.removeEventListener('abort', cancel);
    cancel();
    reader.releaseLock();
  }
}

async function* splitLines(chunks: AsyncIterable<string>): Items<string> {
  let rest = '';
  let endsWithCR = false;
  for await (const chunk of chunks) {
    const text: string = endsWithCR && chunk.startsWith('\n') ? chunk.slice(1) : chunk;
    endsWithCR = text.endsWith('\r');
    const lines = text.split(/\r\n|\r|\n/);
    lines[0] = rest + lines[0];
    rest = lines.pop() ?? '';
    yield* lines;
  }
  if (rest) yield rest;
}

function parseLine(text: string, parseJson: (text: string) => unknown, target: string): unknown {
  try {
    return parseJson(text);
  } catch (cause) {
    const shown = text.length > 80 ? `${text.slice(0, 80)}…` : text;
    throw Object.assign(new SyntaxError(`${target} streamed data that is not JSON: ${shown}`), { cause });
  }
}

type EventSettings = Extract<StreamSettings, { format: 'events' }>;

function formatOf(event: string, { data }: EventSettings): DataFormat {
  return typeof data === 'string' ? data : (data[event] ?? 'auto');
}

function parseData(text: string, format: DataFormat, { parseJson = JSON.parse }: EventSettings, target: string): unknown {
  if (format === 'text') return text;
  if (format === 'json') return parseLine(text, parseJson, target);
  try {
    return parseJson(text);
  } catch {
    return text;
  }
}

async function* parseEvents(lines: AsyncIterable<string>, settings: EventSettings, target: string): Items<ServerSentEvent> {
  let name = '';
  let data: string[] = [];
  let id = '';
  let retry: number | undefined;
  for await (const line of lines) {
    if (line === '') {
      const event = name || 'message';
      const text: string = data.join('\n');
      const isEvent = data.length > 0;
      name = '';
      data = [];
      const extra = { ...(id ? { id } : {}), ...(retry === undefined ? {} : { retry }) };
      retry = undefined;
      const format = formatOf(event, settings);
      if (!isEvent || (text === '' && format === 'json')) continue;
      if (text === settings.terminator) return;
      yield { event, data: parseData(text, format, settings, target), ...extra };
      continue;
    }
    const colon = line.indexOf(':');
    const field = colon === -1 ? line : line.slice(0, colon);
    const value = colon === -1 ? '' : line.slice(colon + 1).replace(/^ /, '');
    if (field === 'data') data.push(value);
    else if (field === 'event') name = value;
    else if (field === 'id' && !value.includes('\0')) id = value;
    else if (field === 'retry' && /^\d+$/.test(value)) retry = Number(value);
  }
}

type Answer = { data: unknown; status: number; contentType: string | undefined; request: Request; response: Response };

async function* readItems(answer: Answer, settings: StreamSettings): Items<unknown> {
  const { data: body, status, request, response } = answer;
  if (!body) return;
  const target = `${request.method} ${request.url.split(/[?#]/)[0]}`;
  const signal = settings.signal ?? request.signal;
  const convert = async (item: unknown): Promise<unknown> => {
    const value = settings.revive ? settings.revive(item) : item;
    const result = await settings.schema?.['~standard'].validate(value);
    if (!result) return value;
    if (!result.issues) return result.value;
    const issues = result.issues.map((issue) => ({
      message: issue.message,
      path: (issue.path ?? []).map((key) => (typeof key === 'object' ? key.key : key)),
    }));
    throw new ValidationError({ part: 'response', issues, value, target, status, request, response });
  };
  const lines = splitLines(readText(body as ReadableStream<Uint8Array>, signal));
  if (settings.format === 'jsonLines') {
    for await (const line of lines) {
      if (!line.trim()) continue;
      const item = await convert(parseLine(line, settings.parseJson ?? JSON.parse, target));
      signal.throwIfAborted();
      yield item;
    }
    return;
  }
  for await (const event of parseEvents(lines, settings, target)) {
    const item = settings.typed === 'event' ? { ...event, ...((await convert(event)) as object) } : { ...event, data: await convert(event.data) };
    signal.throwIfAborted();
    yield item;
  }
}

function isStream(body: unknown): boolean {
  return typeof body === 'object' && body !== null && 'getReader' in body;
}

export async function toStream<
  TItem,
  TResponses,
  ThrowOnError extends boolean = true,
  THeaders = Record<never, never>,
  TInvalid = never,
>(
  call: Promise<RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>>,
  settings: StreamSettings,
): Promise<StreamResult<TItem, TResponses, ThrowOnError, THeaders, TInvalid>> {
  type Result = StreamResult<TItem, TResponses, ThrowOnError, THeaders, TInvalid>;
  const answer = (await call) as Answer;
  if (!answer.response.ok) return { ...answer, stream: undefined } as unknown as Result;
  if (answer.data !== undefined && !isStream(answer.data)) {
    const type = answer.contentType ?? 'no content type';
    const error = new TypeError(`${answer.request.method} ${answer.request.url.split(/[?#]/)[0]} answered with ${type} where the spec declares a stream`);
    throw Object.assign(error, { cause: answer.data });
  }
  const stream = readItems(answer, settings);
  return { ...answer, data: stream, stream } as unknown as Result;
}
