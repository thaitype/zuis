// Checked by `tsc` only: values that new agent kinds or engines add must fit.

import type {
  BotInfo,
  BotList,
  BotStatus,
  ProfileList,
  SendResult,
  StatusReason,
} from "./types";

export const status: BotInfo["status"] = "sleeping";
export const listed: BotList["items"][number]["status"] = "sleeping";
export const reason: BotInfo["reason"] = "sleeping";
export const listedReason: BotList["items"][number]["reason"] = "sleeping";
export const outcome: SendResult["outcome"] = "queued";
export const sentAtStart: NonNullable<BotInfo["sent"]>["outcome"] = "queued";

// @ts-expect-error a status is still a string
export const wrong: BotStatus = 1;
// @ts-expect-error a reason is still a string
export const wrongReason: StatusReason = 1;
export const source: ProfileList["items"][number]["source"] = "shared";
