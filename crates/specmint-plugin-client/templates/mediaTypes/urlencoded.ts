import type { MediaType, MediaTypeContext } from '../mediaTypes{{ext}}';
import { encodeAs, isEncodedBody, partContentType } from '../mediaTypes{{ext}}';
import { baseContentType, isBinaryData, isJsonMediaType, isRecord, isStructured, notNullish, serializeQueryParam } from '../serializers{{ext}}';

function holdsBinaryData(value: unknown): boolean {
  return isBinaryData(value) || (isStructured(value) && Object.values(value as object).some(holdsBinaryData));
}

function serializeProperty(key: string, value: unknown, context: MediaTypeContext): Array<string> {
  if (holdsBinaryData(value)) {
    throw new TypeError(`Cannot send the ${key} property of a urlencoded body, it holds binary data.`);
  }
  const { contentType: declared, ...style } = context.encoding[key] ?? {};
  if (style.style !== undefined || style.explode !== undefined || style.allowReserved !== undefined) {
    return serializeQueryParam(key, value, style);
  }
  if (!notNullish(value)) return [];
  const contentType = partContentType(declared) ?? (isRecord(value) ? 'application/json' : undefined);
  if (isJsonMediaType(contentType) && typeof value !== 'string') {
    return serializeQueryParam(key, value, { contentType: 'application/json' });
  }
  const plain = baseContentType(contentType) === 'text/plain';
  const items = Array.isArray(value) ? value : [value];
  if (contentType === undefined || items.every((item) => typeof item === 'string' || (plain && !isStructured(item)))) {
    return serializeQueryParam(key, value);
  }
  return serializeQueryParam(key, String(encodeAs(value, contentType, context)));
}

export const urlencoded: MediaType = {
  encode: (body, context) => {
    if (isEncodedBody(body)) return body;
    if (!isRecord(body)) throw new TypeError('An application/x-www-form-urlencoded body must be an object.');
    return Object.entries(body)
      .flatMap(([key, value]) => serializeProperty(key, value, context))
      .join('&');
  },
  decode: (response) => response.formData(),
};
