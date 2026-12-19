// What a client should use. `schema.d.ts` is generated and lists the values of
// today as closed unions; a later server may send more, so status and outcome
// are open here. Treat a value you do not know like "unknown".

import type { components } from "./schema";

type Schemas = components["schemas"];
type Open<Known extends string> = Known | (string & {});

export type BotStatus = Open<Schemas["BotStatus"]>;
export type SendOutcome = Open<Schemas["SendOutcome"]>;

export type BotInfo = Omit<Schemas["BotInfo"], "status"> & { status: BotStatus };
export type BotList = Omit<Schemas["BotList"], "items"> & { items: BotInfo[] };
export type SendResult = Omit<Schemas["SendResult"], "outcome"> & {
  outcome: SendOutcome;
};
