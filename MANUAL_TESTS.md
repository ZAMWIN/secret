# Windows smoke test

Use a test account and a private conversation with another test account. Record
`PASS` or `FAIL` in the last column, with the build hash and any failure details.
Live checks are **Manual-pending**. Rows marked **Pending implementation** are
acceptance criteria for future changes; leave their result blank until available.

| # | Steps | Expected result | Status | PASS/FAIL |
| --- | --- | --- | --- | --- |
| 1 | Start from a signed-out profile; submit the phone and code. | Chat list opens; the code never appears in logs. | Manual-pending | ___ |
| 2 | Use a test account with 2FA; try a wrong password, then the right one. | Wrong password keeps the prompt usable; correct password signs in. | Manual-pending | ___ |
| 3 | Close and reopen. Repeat with the configured local MTProto bridge. | Existing session restores; dialogs and history load through the bridge. | Manual-pending | ___ |
| 4 | Disconnect briefly; send a message from the second account and reconnect. | The missed message appears once after update catch-up. | Manual-pending | ___ |
| 5 | Click Chats, Archive, a server folder and Settings in the rail. | Each route opens; the icons remain legible in both themes. | Manual-pending | ___ |
| 6 | Open a chat, resize from minimum to wide, and increase font size. | Short and long bubbles lay out inside the pane; the composer stays at the bottom. | Manual-pending | ___ |
| 7 | Compare a several-days-old dialog preview, its day separator and its bubble. | Preview is relative or numeric; the bubble shows local `HH:MM`. | Manual-pending | ___ |
| 8 | Scroll up for earlier pages while another device sends new messages. | The old visible content stays anchored and new messages do not drag the view down. | Manual-pending | ___ |
| 9 | Send the same text twice rapidly. Then fail a separate send, switch away and back, and retry from the failed bubble's menu. | Both identical sends remain distinct; the retry produces one accepted message. | Manual-pending | ___ |
| 10 | Edit an outgoing message via its menu, then with Up in the empty composer. Cancel one edit with a draft set first. | The correct outgoing row is edited; focus stays in the composer; cancel restores the draft. | Manual-pending | ___ |
| 11 | Delete an outgoing message; cancel the first prompt and confirm the second. Open the menu on an incoming message. | Cancel preserves the row; confirmation removes it; incoming Delete is disabled. | Manual-pending | ___ |
| 12 | Reply to a message and click the reply header while the original is in loaded history. | Reply keeps the original target; the header jumps to it. | Manual-pending | ___ |
| 13 | Forward a message to a second loaded test peer, then inspect both chats. | Destination shows the attributed forward and the source is unchanged. | Manual-pending | ___ |
| 14 | Copy a multiline message from the context menu and paste into Notepad. | Paste reproduces the original plain text and line breaks. | Manual-pending | ___ |
| 15 | Open a large folder, scroll past the first dialog page, inspect its pins. Pin/unpin a chat there and move a separate chat to Archive. | More dialogs appear; excluded peers stay hidden, folder pins keep order, and the archived chat moves to Archive. | Manual-pending | ___ |
| 16 | Search a cached term and a server-only term in a chat; open a result. | Relevant hits appear across the cache and server; the selected result opens at its message. | Partial search Manual-pending; merged paging and jump pending implementation | ___ |
| 17 | Search globally for an exact peer and a distinctive message; open each. | Peer and message results target the correct chats. | Global message search Manual-pending; peer discovery pending implementation | ___ |
| 18 | Open a photo, close the lightbox with Esc, and open the same photo again. | Preview is replaced by the full image; repeat open reuses cached data. | Manual-pending | ___ |
| 19 | Attach a photo with a caption; cancel one upload and retry. | Upload progress is visible; accepted photo and caption appear once. | Attachment Manual-pending; progress, caption and cancellation pending implementation | ___ |
| 20 | Open a static WebP sticker and choose emoji from the composer popup, then send. | Static sticker renders; unsupported stickers show a placeholder; emoji are legible. | Manual-pending | ___ |
| 21 | Type drafts in two chats, switch between them and restart. | Each chat restores its own draft. | Manual-pending | ___ |
| 22 | Have the other account type, go offline, then open its profile. | Typing expires; profile shows permitted presence and peer details. | Typing Manual-pending; peer profile pending implementation | ___ |
| 23 | Change theme, font size and Vim navigation in Settings; clear media cache; restart. | Settings persist, help and account pages open, and cache usage updates. | Manual-pending | ___ |
| 24 | Receive unread messages in several loaded chats; inspect the rail, title and taskbar. Try j/k, Enter, Shift+Enter, Esc and Ctrl+F. | Unread counts agree for the same folder; typing shortcuts do not interfere with navigation. | Badges and shortcuts Manual-pending; Ctrl+F pending implementation | ___ |
| 25 | Cancel log out once, then confirm and restart. | Cancel preserves session; confirmation returns to phone entry and restart remains signed out. | Manual-pending | ___ |
