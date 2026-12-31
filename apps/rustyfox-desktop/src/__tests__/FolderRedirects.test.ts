import { beforeEach, describe, expect, it } from "vitest";
import { applyFolderIdRedirectsToLocalStorage } from "../utils/folderRedirects";

describe("applyFolderIdRedirectsToLocalStorage", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("rewrites and deduplicates all 5 localStorage folder ID stores including chained redirects", () => {
    localStorage.setItem(
      "rf.recentMoveFolders",
      JSON.stringify(["fld_old_sent", "fld_srv_sent", "fld_other"]),
    );
    localStorage.setItem(
      "rf.folderManualOrders",
      JSON.stringify({ acc1: ["fld_old_sent", "fld_old_trash", "fld_srv_sent"] }),
    );
    localStorage.setItem(
      "rf.hiddenFolderIds",
      JSON.stringify({ acc1: ["fld_old_trash", "fld_keep"] }),
    );
    localStorage.setItem(
      "rf.pinnedItems",
      JSON.stringify([
        { kind: "view", id: "unread" },
        { kind: "folder", accountId: "acc1", folderId: "fld_old_sent" },
        { kind: "folder", accountId: "acc1", folderId: "fld_srv_sent" },
      ]),
    );
    localStorage.setItem(
      "rf.recentPaletteItems",
      JSON.stringify([
        {
          kind: "mail",
          id: "m1",
          title: "Hello",
          subtitle: "a@test",
          accountId: "acc1",
          folderId: "fld_old_sent",
        },
        {
          kind: "attachment",
          messageId: "m2",
          partIndex: 0,
          filename: "doc.pdf",
          title: "doc.pdf",
          subtitle: "10 KB",
          accountId: "acc1",
        },
      ]),
    );

    const res = applyFolderIdRedirectsToLocalStorage([
      { old_folder_id: "fld_old_sent", new_folder_id: "fld_mid_sent", account_id: "acc1" },
      { old_folder_id: "fld_mid_sent", new_folder_id: "fld_srv_sent", account_id: "acc1" },
      { old_folder_id: "fld_old_trash", new_folder_id: "fld_srv_trash", account_id: "acc1" },
    ]);

    expect(res.changed).toBe(true);
    expect(res.map).toEqual({
      fld_old_sent: "fld_srv_sent",
      fld_mid_sent: "fld_srv_sent",
      fld_old_trash: "fld_srv_trash",
    });

    expect(JSON.parse(localStorage.getItem("rf.recentMoveFolders")!)).toEqual([
      "fld_srv_sent",
      "fld_other",
    ]);
    expect(JSON.parse(localStorage.getItem("rf.folderManualOrders")!)).toEqual({
      acc1: ["fld_srv_sent", "fld_srv_trash"],
    });
    expect(JSON.parse(localStorage.getItem("rf.hiddenFolderIds")!)).toEqual({
      acc1: ["fld_srv_trash", "fld_keep"],
    });
    expect(JSON.parse(localStorage.getItem("rf.pinnedItems")!)).toEqual([
      { kind: "view", id: "unread" },
      { kind: "folder", accountId: "acc1", folderId: "fld_srv_sent" },
    ]);
    expect(JSON.parse(localStorage.getItem("rf.recentPaletteItems")!)[0].folderId).toBe(
      "fld_srv_sent",
    );

    // Repeating with the same redirects is a clean no-op.
    const repeat = applyFolderIdRedirectsToLocalStorage([
      { old_folder_id: "fld_old_sent", new_folder_id: "fld_srv_sent", account_id: "acc1" },
    ]);
    expect(repeat.changed).toBe(false);
  });
});
