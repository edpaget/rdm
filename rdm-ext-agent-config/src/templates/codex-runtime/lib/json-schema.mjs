// The part of JSON Schema that the canonical workflows use.
const KEYWORDS = new Set(['type', 'properties', 'required', 'additionalProperties', 'items', 'enum',
  'minimum', 'maximum', 'minLength', 'maxLength', 'minItems', 'maxItems', 'description', 'title']);
const TYPES = new Set(['object', 'array', 'string', 'boolean', 'integer', 'number', 'null']);

/** Throws unless `schema` stays within the supported part. */
export function checkSchema(schema) {
  if (!schema || typeof schema !== 'object' || Array.isArray(schema)) throw Error('Unsupported schema');
  if (Object.hasOwn(schema, 'anyOf')) {
    if (Object.keys(schema).length !== 1 || !Array.isArray(schema.anyOf) || !schema.anyOf.length) throw Error('Unsupported anyOf schema');
    schema.anyOf.forEach(checkSchema);
    return;
  }
  for (const key of Object.keys(schema)) if (!KEYWORDS.has(key)) throw Error(`Unsupported schema keyword: ${key}`);
  if (!TYPES.has(schema.type)) throw Error('Unsupported schema type');
  if (schema.type === 'object') {
    if (schema.additionalProperties !== false || !schema.properties) throw Error('Unsupported open object schema');
    for (const child of Object.values(schema.properties)) checkSchema(child);
    for (const key of schema.required ?? []) if (!Object.hasOwn(schema.properties, key)) throw Error('Invalid required schema property');
  }
  if (schema.type === 'array') checkSchema(schema.items);
}

/** Throws an error naming the path of the first mismatch unless `value` matches `schema`. */
export function validateSchema(value, schema) {
  checkSchema(schema);
  function validate(value, rule, path) {
    const fail = () => {throw Error(`Response failed schema validation at ${path}`);};
    if (rule.anyOf) {
      const satisfies = branch => {
        try {validate(value, branch, path); return true;}
        catch {return false;}
      };
      if (!rule.anyOf.some(satisfies)) fail();
      return;
    }
    const matches = rule.type === 'null' ? value === null
      : rule.type === 'array' ? Array.isArray(value)
      : rule.type === 'object' ? value !== null && typeof value === 'object' && !Array.isArray(value)
      : rule.type === 'integer' ? Number.isInteger(value)
      : rule.type === 'number' ? typeof value === 'number' && Number.isFinite(value)
      : typeof value === rule.type;
    if (!matches) fail();
    if (rule.enum && !rule.enum.some(entry => JSON.stringify(entry) === JSON.stringify(value))) fail();
    if (typeof value === 'number' && (value < (rule.minimum ?? -Infinity) || value > (rule.maximum ?? Infinity))) fail();
    if (typeof value === 'string' && ([...value].length < (rule.minLength ?? 0) || [...value].length > (rule.maxLength ?? Infinity))) fail();
    if (rule.type === 'object') {
      for (const key of rule.required ?? []) if (!Object.hasOwn(value, key)) fail();
      for (const key of Object.keys(value)) {
        if (!Object.hasOwn(rule.properties, key)) fail();
        validate(value[key], rule.properties[key], `${path}.${key}`);
      }
    }
    if (rule.type === 'array') {
      if (value.length < (rule.minItems ?? 0) || value.length > (rule.maxItems ?? Infinity)) fail();
      value.forEach((entry, index) => validate(entry, rule.items, `${path}[${index}]`));
    }
  }
  validate(value, schema, '$');
  return true;
}
