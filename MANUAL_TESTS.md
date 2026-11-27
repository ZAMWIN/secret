# Windows smoke test

Use a test account and private conversations with another test account. Record
`PASS` or `FAIL` in the last column, with the build hash and any failure details.
The account owner marks verification **Done** after the Windows smoke. The
offline workload and how to reproduce it are in [FINAL_REPORT.md](FINAL_REPORT.md).

| # | Steps | Expected result | Status | PASS/FAIL |
| --- | --- | --- | --- | --- |
| 1 | Start from a signed-out profile; submit the phone and code. | Chat list opens; the code never appears in logs. | Manual-pending | ___ |
| 2 | Use a test account with 2FA; try a wrong password, then the right one. | Wrong password keeps the prompt usable; correct password signs in. | Manual-pending | ___ |
| 3 | Close and reopen. Repeat with the configured local MTProto bridge. | Existing session restores; dialogs and history load through the bridge. | Manual-pending | ___ |
| 4 | Disconnect briefly; send a message from the second account and reconnect. Open another dialog, then send a reply. | The missed message appears once after catch-up; history and sending use the reconnected session. | Manual-pending | ___ |
| 5 | Click Chats, Archive, a server folder and Settings in the rail. | Each route opens; the icons remain legible in both themes. | Manual-pending | ___ |
| 6 | Open a chat, resize from minimum to wide, and increase font size. | Short and long bubbles lay out inside the pane; the composer stays at the bottom. | Manual-pending | ___ |
| 7 | Compare a several-days-old dialog preview, its day separator and its bubble. | Preview is relative or numeric; the bubble shows local `HH:MM`. | Manual-pending | ___ |
| 8 | Scroll up for earlier pages while another device sends new messages. Open two chats in quick succession. | The old content stays anchored while prepending pages; new messages do not pull the reader down. The last selected chat wins. | Manual-pending | ___ |
| 9 | Send the same text twice, then open the conversation on the other account. Fail a separate send, switch away and back, and retry it from the bubble's menu. | Both identical sends remain distinct and show double checks when read; the retry produces one accepted message. | Manual-pending | ___ |
| 10 | Edit an outgoing message via its menu, then with Up in the empty composer. Cancel one edit with a draft set first. | The correct outgoing row is edited; focus stays in the composer; cancel restores the draft. | Manual-pending | ___ |
| 11 | Delete an outgoing message; cancel the first prompt and confirm the second. Open the menu on an incoming message. | Cancel preserves the row; confirmation removes it; incoming Delete is disabled. | Manual-pending | ___ |
| 12 | Reply to a message and click the reply header while the original is in loaded history. | Reply keeps the original target; the header jumps to it. | Manual-pending | ___ |
| 13 | Forward a message to a second loaded test peer, then inspect both chats. | Destination shows the attributed forward and the source is unchanged. | Manual-pending | ___ |
| 14 | Copy a multiline message from the context menu and paste into Notepad. | Paste reproduces the original plain text and line breaks. | Manual-pending | ___ |
| 15 | Open a large folder, scroll past the first dialog page, inspect its pins. Pin/unpin a chat there and move a separate chat to Archive. | More dialogs appear; excluded peers stay hidden, folder pins keep order, and the archived chat moves to Archive. | Manual-pending | ___ |
| 16 | Search a term that matches cached and older server messages. Load another page, open a result, then jump to latest. | Hits from both sources are deduplicated; the selected message opens in history and latest restores the live feed. | Manual-pending | ___ |
| 17 | Search globally for an exact peer and a distinctive message; open each. | The peer opens the correct chat; the message opens the matching bubble, including in archived chats. | Manual-pending | ___ |
| 18 | Open a photo, close the lightbox with Esc, and open the same photo again. | Preview is replaced by a higher-resolution image; repeat open reuses cached data. | Manual-pending | ___ |
| 19 | Open Attach, enter a caption, choose a photo, cancel while it is uploading, then choose the file again. | Progress is visible. A cancelled upload sends no message. On retry, the accepted photo and caption appear once. | Manual-pending | ___ |
| 20 | Open a static WebP sticker, use the emoji popup and send a message containing ❤️, 👩🏽‍💻 and 🇬🇧 on Windows. | The still sticker renders; unsupported animated stickers show a placeholder. Emoji stay intact and supported system glyphs display in color. | Manual-pending | ___ |
| 21 | Type drafts in two chats, switch between them and restart. | Each chat restores its own draft. | Manual-pending | ___ |
| 22 | Have the other account type; open Profile from the chat header, then have that account go offline. | Typing expires; profile shows the name, public username, copyable ID and only Telegram-permitted presence. | Manual-pending | ___ |
| 23 | Change theme, font size and Vim navigation in Settings; clear media cache; restart. | Settings persist, help and account pages open, and cache usage updates. | Manual-pending | ___ |
| 24 | Receive unread messages in several loaded chats; inspect the rail, title and taskbar. Try j/k, Enter, Shift+Enter, Esc and Ctrl+F. | Unread counts agree for the same folder; Ctrl+F focuses chat search and typing shortcuts do not interfere with navigation. | Manual-pending | ___ |
| 25 | Cancel log out once, then confirm and restart. | Cancel preserves session; confirmation returns to phone entry and restart remains signed out. | Manual-pending | ___ |
