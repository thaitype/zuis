// Checked by `tsc` only: values from a newer server must fit the types.

import type { BotInfo, BotList, BotStatus, SendResult } from "./types";

export const status: BotInfo["status"] = "sleeping";
export const listed: BotList["items"][number]["status"] = "sleeping";
export const outcome: SendResult["outcome"] = "queued";

// @ts-expect-error a status is still a string
export const wrong: BotStatus = 1;
