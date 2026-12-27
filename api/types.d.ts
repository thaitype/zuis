// What a client should use. `schema.d.ts` is generated and lists the known values
// as closed unions. New agent kinds and engines add values, so status, reason and
// outcome are open here. Treat a value you do not know like "unknown" (@ref API-1).

import type { components } from "./schema";

type Schemas = components["schemas"];
type Open<Known extends string> = Known | (string & {});

export type BotStatus = Open<Schemas["BotStatus"]>;
export type ProfileSource = Open<Schemas["ProfileSource"]>;
export type StatusReason = Open<Schemas["StatusReason"]>;
export type SendOutcome = Open<Schemas["SendOutcome"]>;

export type SendResult = Omit<Schemas["SendResult"], "outcome"> & {
  outcome: SendOutcome;
};
export type BotInfo = Omit<Schemas["BotInfo"], "status" | "reason" | "sent"> & {
  status: BotStatus;
  reason: StatusReason;
  sent?: SendResult | null;
};
export type BotList = Omit<Schemas["BotList"], "items"> & { items: BotInfo[] };
export type ProfileInfo = Omit<Schemas["ProfileInfo"], "source"> & {
  source: ProfileSource;
};
export type ProfileList = Omit<Schemas["ProfileList"], "items"> & {
  items: ProfileInfo[];
};
