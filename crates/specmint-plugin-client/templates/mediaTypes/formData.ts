import type { MediaType, MediaTypeContext } from '../mediaTypes{{ext}}';
import { encodeAs, isEncodedBody, partContentType } from '../mediaTypes{{ext}}';
import { baseContentType, isJsonMediaType, isRecord, isStructured, jsonReplacer, notNullish, toValue } from '../serializers{{ext}}';

function appendBytes(formData: FormData, key: string, value: Blob | BufferSource, contentType: string | undefined): void {
  const blob = value instanceof Blob ? value : new Blob([value]);
  if (blob.type || !contentType) {
    formData.append(key, blob);
    return;
  }
  formData.append(key, new Blob([blob], { type: contentType }), value instanceof File ? value.name : 'blob');
}

function appendPart(
  formData: FormData,
  key: string,
  value: unknown,
  declared: string | undefined,
  context: MediaTypeContext,
): void {
  if (!notNullish(value)) return;
  const contentType = partContentType(declared);
  if (value instanceof Blob || value instanceof ArrayBuffer || ArrayBuffer.isView(value)) {
    appendBytes(formData, key, value as Blob | BufferSource, contentType);
    return;
  }
  const structured = isStructured(value);
  if (contentType === undefined) {
    if (declared && structured) {
      throw new TypeError(`Cannot encode the ${key} part as ${declared}, pass it as a Blob with a concrete type.`);
    }
    formData.append(key, structured ? JSON.stringify(value, jsonReplacer) : toValue(value));
    return;
  }
  if (isJsonMediaType(contentType)) {
    formData.append(key, new Blob([JSON.stringify(value, jsonReplacer)], { type: contentType }));
    return;
  }
  if (baseContentType(contentType) === 'text/plain' && !structured) {
    formData.append(key, toValue(value));
    return;
  }
  const encoded = encodeAs(value, contentType, context);
  formData.append(key, new Blob([encoded as BlobPart], { type: contentType }));
}

const delimiters: Partial<Record<string, string>> = { spaceDelimited: ' ', pipeDelimited: '|' };

function toFormData(body: Record<string, unknown>, context: MediaTypeContext): FormData {
  const formData = new FormData();
  for (const [key, value] of Object.entries(body)) {
    const { contentType, style, explode } = context.encoding[key] ?? {};
    const exploded = explode ?? (style !== 'spaceDelimited' && style !== 'pipeDelimited');
    if (Array.isArray(value) && !exploded && !value.some(isStructured)) {
      formData.append(key, value.filter(notNullish).map(toValue).join(delimiters[style ?? 'form'] ?? ','));
      continue;
    }
    for (const item of Array.isArray(value) ? value : [value]) appendPart(formData, key, item, contentType, context);
  }
  return formData;
}

export const multipartFormData: MediaType = {
  encode: (body, context) => {
    if (isEncodedBody(body)) return body;
    if (!isRecord(body)) throw new TypeError('A multipart/form-data body must be an object.');
    return toFormData(body, context);
  },
  decode: (response) => response.formData(),
};
