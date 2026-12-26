import type { MediaType } from '../mediaTypes{{ext}}';
import type { BodyEncoding, QueryParamStyle } from '../serializers{{ext}}';
import { isEncodedBody, isJsonMediaType, jsonReplacer } from '../mediaTypes{{ext}}';
import { isRecord, serializeQueryParam } from '../serializers{{ext}}';

function isStyled(encoding: BodyEncoding | undefined): boolean {
  return encoding?.style !== undefined || encoding?.explode !== undefined || encoding?.allowReserved !== undefined;
}

function serializeUrlencoded(body: Record<string, unknown>, encoding: Record<string, BodyEncoding>): string {
  const parts: Array<string> = [];
  for (const [key, value] of Object.entries(body)) {
    const propertyEncoding = encoding[key];
    if (value !== undefined && value !== null && !isStyled(propertyEncoding) && isJsonMediaType(propertyEncoding?.contentType)) {
      parts.push(`${encodeURIComponent(key)}=${encodeURIComponent(JSON.stringify(value, jsonReplacer))}`);
      continue;
    }
    const style: QueryParamStyle = { ...propertyEncoding };
    delete style.contentType;
    parts.push(...serializeQueryParam(key, value, style));
  }
  return parts.join('&');
}

export const urlencoded: MediaType = {
  encode: (body, { config }) => {
    if (isEncodedBody(body)) return body;
    if (!isRecord(body)) throw new TypeError('An application/x-www-form-urlencoded body must be an object.');
    return serializeUrlencoded(body, config.styles?.body ?? {});
  },
  decode: (response) => response.formData(),
};
