# Factory values come from the schema, then from generic property names

Factories picked values with field rules written for one product's spec, and every spec got them. kubb v5's faker printer reads only the schema and removed its per-property `mapper`, but a bare `firstName: string` then gets random letters. specmint keeps a short list of property-name conventions that hold for any API, applied only where the schema says nothing more, and drops every rule that served one product.

## Consequences

- The schema wins: a `format`, `pattern`, length bound or `minimum`/`maximum` decides the value, and a property name is read only when none is set. Number bounds follow the schema, with exclusive bounds moved inward for integers; a lone bound keeps the default range when it fits, else a range of 10,000 next to it.
- Property names are matched in snake case, so `firstName`, `first_name` and `FirstName` are one name. The list covers person names, contact details, addresses, web addresses, free text and colours, and maps to faker's own helpers (`firstName` → `faker.person.firstName()`), so a locale's factories look local.
- A string `id` or `*_id` is no UUID unless its format says so, booleans are random, a `decimal` string is a number in the default range, and a `oneOf` without a discriminator picks any arm. No GTIN length, latitude range or product field list remains.
- A paginated list is an object with exactly one array property and pagination counters (`count`/`total`, `page`, `pages`/`total_pages`, `page_size`/`per_page`/`limit`, `offset`) beside it or up to three objects down. Only there does the factory sync them: the count to the list's length, the page to 1, the offset to 0 and the page count to the count over the page size, leaving any counter the caller's overrides set. The same names anywhere else get schema values.
- There is no config for per-property values, as in kubb v5: a test passes overrides to the factory call.
