import type { MediaType } from '../mediaTypes{{ext}}';
import type { BodyEncoding } from '../serializers{{ext}}';
import { isEncodedBody, isJsonMediaType, jsonReplacer } from '../mediaTypes{{ext}}';
import { isRecord, notNullish, toValue } from '../serializers{{ext}}';

function appendPart(formData: FormData, key: string, value: unknown, contentType: string | undefined): void {
  if (!notNullish(value)) return;
  if (value instanceof Blob) {
    formData.append(key, value);
    return;
  }
  if ((typeof value === 'object' && !(value instanceof Date)) || isJsonMediaType(contentType)) {
    const encoded = JSON.stringify(value, jsonReplacer);
    formData.append(key, contentType ? new Blob([encoded], { type: contentType }) : encoded);
    return;
  }
  formData.append(key, toValue(value));
}

const delimiters: Partial<Record<string, string>> = { spaceDelimited: ' ', pipeDelimited: '|' };

function isScalar(item: unknown): boolean {
  return typeof item !== 'object' || item === null || item instanceof Date;
}

function toFormData(body: Record<string, unknown>, encoding: Record<string, BodyEncoding>): FormData {
  const formData = new FormData();
  for (const [key, value] of Object.entries(body)) {
    const { contentType, style, explode } = encoding[key] ?? {};
    const exploded = explode ?? (style !== 'spaceDelimited' && style !== 'pipeDelimited');
    if (Array.isArray(value) && !exploded && value.every(isScalar)) {
      formData.append(key, value.filter(notNullish).map(toValue).join(delimiters[style ?? 'form'] ?? ','));
      continue;
    }
    for (const item of Array.isArray(value) ? value : [value]) appendPart(formData, key, item, contentType);
  }
  return formData;
}

export const multipartFormData: MediaType = {
  encode: (body, { config }) => {
    if (isEncodedBody(body)) return body;
    if (!isRecord(body)) throw new TypeError('A multipart/form-data body must be an object.');
    return toFormData(body, config.styles?.body ?? {});
  },
  decode: (response) => response.formData(),
};
