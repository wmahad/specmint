# Operation type names

Names follow kubb v5. For an operation `listPets`:

| Type | Name |
| --- | --- |
| A response, per status | `ListPetsStatus200`, `ListPetsStatus4xx`, `ListPetsStatusDefault` |
| The success response | `ListPetsResponse` |
| Every response | `ListPetsResponses` |
| Response headers | `ListPetsStatus200Headers` |
| The request body | `ListPetsBody` |
| Path, query, header and cookie parameters | `ListPetsPath`, `ListPetsQuery`, `ListPetsHeaders`, `ListPetsCookies` |
| Every option | `ListPetsOptions` |
| One of several content types | `ListPetsBodyJson`, `ListPetsStatus200Xml` |
| An inline enum | `ListPetsQueryStatus` |

Other plugins build on these names:

| Plugin | Names |
| --- | --- |
| `faker` | `createListPetsStatus200`, `createListPetsResponse` |
| `zod` | `listPetsStatus200Schema`, `listPetsBodySchema`, `listPetsQueryLimitSchema`, `listPetsErrorSchema` |
| `msw` | `listPetsHandler`, `listPetsHandlerResponse4xx` |

## When a name is taken

A name that a schema or an earlier operation already has gets a suffix, such as `ListPetsBody_2`, and is reported as a [spec problem](validation.md). When an inline JSON body or response is the same schema as the component with that name, the component is used instead.

`ListPetsResponse` is left out when one of the operation's responses references a schema of that name.
