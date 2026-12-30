# Telegram Desktop feature comparison

Windows baseline, 2026-12-28: tg-rs `9a4ecda` with TDLib and [Telegram Desktop at 1fdd0ea](https://github.com/telegramdesktop/tdesktop/tree/1fdd0ea143accc8b5d917e95144cfc5f73e06395/Telegram/SourceFiles).
Each row covers one workflow or a group of related controls. Coverage varies within a group, so counting rows cannot measure the percentage of everyday use covered.

[Media](#media) · [Messages](#messages) · [Chats](#chats) · [Groups](#groups) · [Accounts](#accounts) · [Services](#services) · [Calls](#calls) · [Desktop](#desktop)

| Coverage | Meaning |
| --- | --- |
| ✅ | The narrow behaviour stated here has an **Auto** check. Applies only to the tested local outcome. |
| 🔵 | The client implements the action. Account or Windows verification is **Manual-pending**. |
| 🟡 | Part of the workflow works. The last column identifies the missing step. |
| ❌ | No usable client action found for this workflow. A label or a schema type alone does not count. |
| ⚪ | Explicitly deferred by the owner. Keep the reason and decision in the [work queue](BACKLOG.md) or [journal](PROGRESS.md). |

**Reading the tables.** Desktop paths start at `Telegram/SourceFiles/`. TDLib names are examples from the [pinned 1.8.61 schema](../vendor/tdlib-rs/tl/api_1.8.61.tl). On a gap row they identify possible integration points; rights, client bindings and server availability still need checking. “Local” means the step needs client work such as rendering, capture or Windows integration.

Client filenames refer to [tg-app](../crates/tg-app/src/), [tg-ui](../crates/tg-ui/src/) or [td-core](../crates/td-core/src/). Check the [action list](../crates/tg-app/src/action.rs), [client interface](../crates/tg-app/src/client.rs), [TDLib adapter](../crates/tg-app/src/td_real.rs) and [UI events](../crates/tg-ui/src/message.rs) together. The [feature matrix](FEATURES.md) holds test coverage; the [journal](PROGRESS.md) holds owner results. Update the affected row when a workflow changes. [Milestones](ROADMAP.md#product-direction) and [release criteria](MVP.md) are maintained separately.

## Telegram Desktop 7.6 and 7.5.4

The [Desktop changelog](https://github.com/telegramdesktop/tdesktop/blob/dev/changelog.txt)
adds these checks to the Windows baseline (reviewed 2026-12-30):

- **7.6, 29 December:** tg-rs lacks undo for destructive actions, a bubble-free
  chat style, Markdown block quotes and GIF replacement while editing. Other
  gaps include date ranges for account export, call shortcuts and command-line
  controls for proxies, themes and notifications. Shaped video messages,
  collectible usernames, wallet gifts and AI provider selection require
  separate service and API checks.
- **7.5.4, 22 December:** check incoming messages while dialogs load, including
  repeated delivery and identical message IDs in different chats. Sleep and
  network changes still need live reconnect checks. Bulk archive, mute and
  delete, forum and topic export, animated avatar power controls and public
  channel privacy confirmation remain gaps.

## Media

Playback dependencies still need an **OWNER DECISION** in the [decision registry](decisions/DECISIONS.md). The [static preview design](decisions/DECISIONS.md#static-sticker-previews-2026-12-26) limits downloads to the selected image.

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| 🟡 Static stickers in history | `history/view/media/history_view_sticker.cpp` | `messageSticker`, `downloadFile` | WebP original or TGS/WebM thumbnail. With auto-download off, `worker.rs` decodes cached previews locally. The cause of the owner's individual fallbacks still needs live verification. |
| ✅ Unavailable sticker fallback | `history/view/media/history_view_sticker.cpp` | Local | `feed.rs::sticker_fallback_uses_a_compact_label_for_missing_emoji`; `worker.rs` tests missing files and failed decode. |
| ❌ TGS and WebM motion | `history/view/media/history_view_sticker_player.cpp` | `stickerFormatTgs`, `stickerFormatWebm` + local decoders | No player, frame scheduling or bounded animation cache. |
| 🟡 Choose and send a sticker | `chat_helpers/stickers_list_widget.cpp` | `getStickers`, `getFile`, `downloadFile`, `inputMessageSticker` | The floating grid shows [static previews](tdlib-cookbook.md#sticker-previews) and sends the original. Missing pack navigation and animated tiles. |
| ❌ Install, reorder, archive and search packs | `boxes/sticker_set_box.cpp` | `getInstalledStickerSets`, `changeStickerSet`, `searchStickerSets` | No pack manager. |
| ❌ Create or edit a sticker | `editor/` | `createNewStickerSet`, `addStickerToSet` | Needs a sticker editor and upload workflow. |
| 🔵 Photo preview, full image and zoom | `media/view/` | `messagePhoto`, `downloadFile` | `td_real.rs` selects sizes; `feed.rs` and `shell.rs` open and zoom the photo. |
| 🟡 Animation in history | `history/view/media/history_view_gif.cpp` | `messageAnimation` | `feed.rs` can show a decoded still and open its file externally. No inline loop; MP4 frame extraction unverified. |
| ❌ GIF search, saved GIFs and send | `chat_helpers/gifs_list_widget.cpp` | `getSavedAnimations`, `inputMessageAnimation` | `composer.rs` explicitly shows search unavailable. |
| 🟡 Voice playback | `media/player/` | `messageVoiceNote`, `openMessageContent` | `feed.rs` and `links.rs` offer an external player for eligible files. Missing waveform, seek, speed and listened state. |
| ❌ Voice recording | `history/view/controls/history_view_voice_record_bar.cpp` | `inputMessageVoiceNote` + local capture | No microphone recording, cancel or preview. |
| 🟡 Round video playback | `history/view/media/history_view_video_message_seek.cpp` | `messageVideoNote` | `feed.rs` shows a file tile. No circular inline player or floating continuation. |
| ❌ Round video recording | `ui/controls/round_video_recorder.cpp` | `inputMessageVideoNote` + local capture | No camera or microphone capture workflow. |
| 🟡 Music and playlists | `media/player/` | `messageAudio` | `feed.rs` shows a tile. Missing in-app queue, controls and Windows media keys. |
| 🟡 Video playback and streaming | `media/streaming/` | `messageVideo`, `downloadFile` | `links.rs` can open downloaded video. Missing video surface, buffering, seek and picture-in-picture. |
| ❌ Voice and video transcription | `history/view/history_view_transcribe_button.cpp` | `recognizeSpeech` | No request or transcript view. |
| 🔵 Send a document | `boxes/send_files_box.cpp` | `inputMessageDocument` | `shell.rs` file picker → `td_real.rs::send_file`; `worker.rs` preserves upload route on retry. |
| 🟡 Receive and open documents | `history/view/media/history_view_document.cpp` | `messageDocument`, `downloadFile` | `links.rs` restricts external opening by extension. Missing a general Save As flow. |
| 🟡 Send as photo or video with caption | `boxes/send_files_box.cpp` | `inputMessagePhoto`, `inputMessageVideo` | Pasted photos support preview, an optional caption and confirmation. File attachments still send as documents. Missing video send and compression choice. |
| ❌ Albums and grouped layout | `history/view/media/history_view_media_grouped.cpp` | `sendMessageAlbum`, `message` | No multiple-file album preparation or grouping by media album ID. |
| ❌ Edit media and apply spoilers | `editor/` | `editMessageMedia`, `editMessageCaption` | No crop, draw, trim, spoiler or replacement UI. |
| ❌ Shared media and downloads | `info/media/`, `info/downloads/` | `searchChatMessages`, `searchFileDownloads` | No per-chat media gallery or central download manager. |
| 🟡 Automatic downloads | `boxes/auto_download_box.cpp` | `getAutoDownloadSettingsPresets` | One [preview setting](STORAGE.md#downloads) applies from startup. Attachments require an explicit request. No per-network, peer or size rules. |

## Messages

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| 🔵 Text send, acknowledgement and retry | `api/api_sending.cpp` | `sendMessage`, `updateMessageSendSucceeded`, `updateMessageSendFailed` | `worker.rs`, `td_live.rs` reconcile optimistic rows and failures. |
| 🔵 Edit text and delete with allowed scope | `history/view/history_view_context_menu.cpp` | `getMessageProperties`, `editMessageText`, `deleteMessages` | `message_menu.rs` checks rights; `worker.rs` applies results. |
| 🔵 Copy text, URL or message link | `history/view/history_view_context_menu.cpp` | `getMessageLink` + local clipboard | `message_menu.rs` distinguishes text, preview URL and message link. |
| 🟡 Format text | `chat_helpers/message_field.cpp` | `formattedText`, `textEntity` | `text.rs`, `td_markup.rs`, `td_real.rs::outgoing_text` support basic markup. Missing rich editing, spoiler reveal and faithful block formatting. |
| 🟡 Select text | `history/view/history_view_keyboard_text_selection.cpp` | Local | `shell.rs` uses a read-only overlay. No direct drag selection across bubbles. |
| 🟡 Drafts | `data/data_drafts.cpp` | `draftMessage`, `setChatDraftMessage` | `persist.rs` saves local drafts; `td_real.rs` reads server text. No server draft write. |
| 🔵 Reply, show excerpt and jump | `history/view/history_view_reply.cpp` | `inputMessageReplyToMessage`, `getMessage` | `td_real.rs::map_reply`, `feed.rs` and `worker.rs` handle excerpt and navigation. |
| 🟡 Quote part of a message | `history/view/history_view_rich_quote.cpp` | `inputTextQuote` | Incoming quotes can populate excerpts. No outgoing range picker or highlighted source range. |
| 🟡 Forward to several chats | `history/view/controls/history_view_forward_panel.cpp` | `forwardMessages` | `shell.rs` selects targets. Missing multi-row selection and sender/caption options. |
| ❌ Schedule, send silently or when online | `history/view/history_view_scheduled_section.cpp` | `messageSendOptions`, `getChatScheduledMessages` | No send options or scheduled queue UI. |
| 🔵 Toggle allowed emoji reactions | `history/view/reactions/` | `getMessageAvailableReactions`, `addMessageReaction`, `removeMessageReaction` | `worker.rs` updates the chip and rolls back rejected actions. |
| ❌ Custom emoji, paid reactions and reactor list | `history/view/reactions/` | `getCustomEmojiStickers`, `addPendingPaidMessageReaction`, `getMessageAddedReactions` | No custom glyph renderer, Stars confirmation or reactor browser. |
| ✅ Single emoji sizing | `history/view/media/history_view_large_emoji.cpp` | Local | `feed.rs::single_emoji_detection_covers_sequences_and_rejects_text` checks the size decision. |
| 🟡 URL previews | `history/view/media/history_view_web_page.cpp` | `linkPreview`, `getLinkPreview` | `feed/cards.rs` shows a text card. Missing rich media, compose preview controls and Telegram-specific actions. |
| 🟡 Telegram links | `core/local_url_handlers.cpp` | `getInternalLinkType`, `getMessageLinkInfo` | `links.rs` opens HTTP(S) externally. No general in-app `t.me` or `tg:` routing. |
| 🔵 Vote in a poll or quiz | `history/view/media/history_view_poll.cpp` | `setPollAnswer` | `feed/cards.rs`, `worker.rs` show choices and results and submit answers. |
| ❌ Create, close and inspect polls | `boxes/create_poll_box.cpp` | `inputMessagePoll`, `stopPoll`, `getPollVoters` | No poll editor or voter list. |
| 🟡 Checklists | `history/view/media/history_view_todo_list.cpp` | `markChecklistTasksAsDone`, `inputMessageChecklist` | `feed/cards.rs` toggles existing tasks. Creation and structural edits are missing. |
| 🟡 Service and unsupported messages | `history/view/history_view_service_message.cpp` | `messageChatChangeTitle`, `messageUnsupported` | `td_real.rs` maps summaries and `feed/cards.rs` renders service rows. A generic unsupported payload cannot identify the original content by itself. |
| ❌ Share contacts, locations or live locations | `history/view/media/history_view_location.cpp` | `inputMessageContact`, `inputMessageLocation`, `editMessageLiveLocation` | No contact picker, map or location controls. |
| ❌ Translate text or chats | `boxes/translate_box.cpp` | `translateMessageText`, `translateText` | No translation action or language selector. |
| ❌ Instant View and rich articles | `iv/` | `getWebPageInstantView` | Missing article navigation and renderer. Rich document composition in `iv/editor/` needs a separate compatibility check. |

## Chats

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| 🔵 Dialog order, badges, archive and chat pins | `dialogs/dialogs_widget.cpp` | `getChats`, `addChatToList`, `toggleChatIsPinned` | `sidebar.rs`, `rail.rs`, `td_live.rs` handle positions and unread totals. |
| 🔵 Create, edit, delete and reorder folders | `boxes/filters/` | `createChatFolder`, `editChatFolder`, `deleteChatFolder`, `reorderChatFolders` | `shell.rs` folder forms and `td_real.rs` server operations. |
| ❌ Share and import folder links | `api/api_chat_filters.cpp` | `createChatFolderInviteLink`, `checkChatFolderInviteLink` | No sharing or import flow. |
| 🔵 Saved Messages identity | `history/view/history_view_top_bar_widget.cpp` | `getMe`, `chatTypePrivate` | `state.rs` identifies the loaded self-chat by private peer. Sidebar bookmark, header, info panel, drawer and search use that identity. Live verification pending. |
| ❌ Saved Messages by source and tag | `data/data_saved_sublist.cpp` | `loadSavedMessagesTopics`, `getSavedMessagesTags` | No sublists or tag filtering. |
| 🔵 History, paging and jump to latest | `history/view/history_view_list_widget.cpp` | `getChatHistory`, `openChat`, `closeChat` | `worker.rs`, `feed.rs` handle both directions, anchoring and chat switches. |
| 🔵 Read receipts and typing | `history/history_widget.cpp` | `viewMessages`, `sendChatAction` | `worker.rs`, `td_live.rs` handle confirmation, failed reads and typing. |
| ❌ Mark unread and clear mentions or reactions | `window/window_peer_menu.cpp` | `toggleChatIsMarkedAsUnread`, `readAllChatMentions`, `readAllChatReactions` | No corresponding user actions. |
| 🟡 Pin, unpin and jump to pinned messages | `history/view/history_view_pinned_bar.cpp` | `getChatPinnedMessage`, `pinChatMessage`, `unpinChatMessage` | `shell.rs` shows one bar. Other clients' pins refresh on reselect. Missing pinned history browser. |
| 🔵 Global and in-chat message search | `api/api_messages_search.cpp` | `searchMessages`, `searchChatMessages` | `shell.rs`, `worker.rs`, `state.rs` merge hits and suppress stale results. |
| ❌ Search by sender, date, media or public post | `dialogs/dialogs_search_from_controllers.cpp`, `dialogs/dialogs_search_posts.cpp` | `getChatMessageByDate`, `searchChatMessages`, `searchPublicPosts` | No advanced filters, calendar or public-post view. |
| 🔵 Mute a chat | `window/window_peer_menu.cpp` | `setChatNotificationSettings` | `shell.rs` and `td_real.rs` support per-chat mute. |
| 🔵 Clear history and delete chat | `window/window_peer_menu.cpp` | `deleteChatHistory`, `deleteChat` | `shell.rs` confirmations; `td_real.rs` dispatches the chosen operation. |
| ❌ Auto-delete timer | `history/view/controls/history_view_ttl_button.cpp` | `setChatMessageAutoDeleteTime` | No timer editor. |

## Groups

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| 🟡 Group and channel history | `history/view/history_view_message.cpp` | `message`, `updateMessageInteractionInfo` | `feed.rs` displays authors, signatures and views. Advanced post controls are missing. |
| ❌ Create and configure a group or channel | `boxes/peers/` | `createNewBasicGroupChat`, `createNewSupergroupChat`, `setChatTitle` | No creation wizard, public address or group settings. |
| ❌ Members, admins, restrictions and permissions | `boxes/peers/` | `getSupergroupMembers`, `setChatMemberStatus`, `setChatPermissions` | No management pages or moderation actions. |
| ❌ Invite links, join requests and joining | `api/api_chat_invite.cpp` | `createChatInviteLink`, `processChatJoinRequest`, `joinChatByInviteLink` | No invite preview or request management. |
| ❌ Forum topics and topic history | `data/data_forum.cpp` | `getForumTopics`, `getForumTopicHistory`, `createForumTopic` | No topic navigation, scoped history or topic composer. |
| ❌ Comments, replies threads and linked groups | `data/data_replies_list.cpp` | `getMessageThread`, `getMessageThreadHistory`, `setChatDiscussionGroup` | Reply jumps do not open discussion threads. |
| ❌ Channel direct messages and suggested posts | `history/view/controls/history_view_suggest_options.cpp` | `getDirectMessagesChatTopicHistory`, `approveSuggestedPost` | No inbox, proposal review or negotiation. |
| ❌ Recent actions and spam reports | `history/admin_log/` | `getChatEventLog`, `reportChat` | No audit viewer or report dialog. |
| ❌ Statistics, boosts and revenue | `info/channel_statistics/` | `getChatStatistics`, `getChatBoostStatus`, `getChatRevenueStatistics` | No charts, boost management or revenue UI. |
| ❌ Sponsored message interactions | `history/view/history_view_sponsored_click_handler.cpp` | `getChatSponsoredMessages`, `reportChatSponsoredMessage` | No sponsored-post workflow. |

## Accounts

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| 🔵 Phone, code and two-step password sign-in | `intro/intro_phone.cpp`, `intro/intro_password_check.cpp` | `setAuthenticationPhoneNumber`, `checkAuthenticationCode`, `checkAuthenticationPassword` | `auth.rs`, `shell.rs` implement staged login. |
| 🔵 QR sign-in and back | `intro/intro_qr.cpp` | `requestQrCodeAuthentication` | `auth.rs`, `shell.rs` present the code and provide a way back. |
| ❌ Sign-up, email and passkey login | `intro/intro_signup.cpp`, `intro/intro_email.cpp`, `webauthn/` | `registerUser`, `checkAuthenticationEmailCode`, `checkAuthenticationPasskey` | Missing these authentication screens and device flow. |
| 🔵 Restore one account and log out | `main/` | `getAuthorizationState`, `logOut` | `startup.rs`, `td_real.rs`, `shell.rs` manage one active account. |
| ❌ Multiple accounts | `main/main_domain.cpp` | Per-account TDLib clients + local state | Missing account switcher, isolated state and notification routing. |
| 🟡 Profiles, presence and blocking | `info/profile/` | `getUserFullInfo`, `setMessageSenderBlockList` | `shell.rs`, `td_real.rs` expose a profile dock and block toggle. No full member, media or common-group tabs. |
| ❌ Edit profile, photo and username | `settings/sections/settings_information.cpp` | `setName`, `setBio`, `setProfilePhoto`, `setUsername` | No profile editor. |
| ❌ Browse and manage contacts | `boxes/contacts_box.cpp` | `getContacts`, `addContact`, `removeContacts` | No address book or contact editor. |
| ❌ Privacy rules and blocked users list | `settings/sections/settings_privacy_security.cpp` | `setUserPrivacySettingRules`, `getBlockedMessageSenders` | No rules editor, exceptions or block list. |
| ❌ Devices and connected websites | `settings/sections/settings_active_sessions.cpp` | `getActiveSessions`, `getConnectedWebsites` | No devices or website management screens. |
| ❌ Configure two-step verification and passkeys | `settings/cloud_password/`, `settings/sections/settings_passkeys.cpp` | `setPassword`, `getLoginPasskeys` | No setup or recovery settings. |
| ❌ Local passcode and auto-lock | `settings/sections/settings_local_passcode.cpp` | Local | No lock screen or timeout policy. |
| ❌ Export chat or account data | `export/` | Local export with paged data | No export wizard, progress UI or output generation workflow. |

## Services

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| ❌ Bot keyboard and callback buttons | `chat_helpers/bot_keyboard.cpp` | `replyMarkupInlineKeyboard`, `getCallbackQueryAnswer` | No markup buttons below messages or bot keyboard. |
| ❌ Command, mention and hashtag suggestions | `chat_helpers/field_autocomplete.cpp` | `searchChatMembers`, `searchHashtags`, `botCommand` | No composer suggestion list. |
| ❌ Inline bots | `inline_bots/` | `getInlineQueryResults`, `sendInlineQueryResultMessage` | No inline results panel or result sending. |
| ❌ Mini Apps and games | `inline_bots/`, `history/view/media/history_view_game.cpp` | `openWebApp`, `getWebAppUrl` + local web view | Missing launch, permissions, isolation and lifecycle. |
| ❌ Stories, reactions, publishing and albums | `media/stories/` | `getStory`, `setStoryReaction`, `postStory`, `getChatStoryAlbums` | No stories strip, viewer or editor. |
| ❌ Premium and emoji status | `settings/sections/settings_premium.cpp` | `getPremiumState`, `setEmojiStatus` | No Premium or status picker. |
| ❌ Stars, gifts, collectibles and giveaways | `boxes/star_gift_box.cpp`, `info/peer_gifts/` | `getAvailableGifts`, `sendGift`, `getReceivedGifts`, `getGiveawayInfo` | Summaries only; no balance, gift or giveaway workflow. |
| ❌ Invoices, payments and paid media | `payments/` | `getPaymentForm`, `sendPaymentForm` | No checkout or receipt UI. |
| ❌ Business tools and quick replies | `settings/business/` | `setBusinessAwayMessageSettings`, `loadQuickReplyShortcuts` | No business settings, automation or shortcut editor. |
| ❌ Telegram Passport | `passport/` | `getPassportAuthorizationForm` | No identity form workflow. |
| ❌ Wallet and TON Connect | `wallet/` | Integration requires separate assessment | No wallet or connection UI. |
| ❌ Embedded widgets and AI editing | `tgw/`, `boxes/compose_ai_box.cpp` | Compatibility with the pinned schema needs review | No widget runtime or AI editor. |

## Calls

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| ❌ Voice and video calling | `calls/` | `createCall`, `acceptCall` + local media engine | Call summaries only. Missing incoming and outgoing call UI, device control and media transport. |
| ❌ Recent calls and redial | `calls/` | `searchCallMessages` | No calls list or redial action. |
| ❌ Group calls and video chats | `calls/group/` | `createVideoChat`, `joinVideoChat`, `getGroupCallParticipants` | No room, participant grid or moderator controls. |
| ❌ Screen sharing | `calls/group/ui/` | `startGroupCallScreenSharing` + local capture | Needs a source picker, capture, encoding and call integration. |
| ❌ Live streams and recording | `calls/group/` | `getGroupCallStreamSegment`, `startGroupCallRecording` | No stream viewer or recording controls. |

## Desktop

Settings → Performance selects the [renderer and wgpu API](ROADMAP.md#graphics-api-selection).
The Linux runtime check remains Manual-pending.

| Workflow | Desktop | TDLib / local | tg-rs evidence or remaining work |
| --- | --- | --- | --- |
| ✅ Escape and edit-last key handling | `history/history_widget.cpp` | Local | `shell.rs::escape_closes_every_panel_and_arrow_up_is_scoped` checks routing. |
| 🟡 Keyboard preferences | `settings/sections/settings_shortcuts.cpp` | Local | `shell.rs` supports Enter preference and fixed shortcuts. No rebinding UI. |
| ✅ Switch light and dark preference | `window/themes/` | Local | `shell.rs::theme_toggle_flips_preference_and_settings` checks state; visual comparison remains Manual-pending. |
| ❌ Custom themes, chat backgrounds and editor | `window/themes/` | `setChatBackground` + local theme engine | No import, per-chat wallpaper picker or palette editor. |
| 🟡 Text and interface scaling | `settings/sections/settings_chat.cpp` | Local | `shell.rs` supports font scaling. No full interface scale controls. |
| ❌ Language packs and spellchecking | `lang/`, `boxes/language_box.cpp` | `getLanguagePackStrings` + local dictionaries | No language switcher, plural rules or spellchecking controls. |
| 🟡 Windows notifications and unread badge | `window/notifications_manager.cpp` | `setScopeNotificationSettings` + local notifications | `tray.rs`, `taskbar.rs` handle balloons and badges. Missing grouped notifications, reply actions, sound and exception editor. |
| 🟡 Tray and startup | `tray.cpp`, `_other/startup_task_win.cpp` | Local | `tray.rs`, `shell.rs` restore the window; environment option for minimized startup. No startup registration UI. |
| ❌ Independent chat windows | `window/` | Local | No separate conversation windows or saved window groups. |
| 🔵 Proxy management and reconnect | `boxes/connection_box.cpp` | `addProxy`, `enableProxy`, `pingProxy` | `shell.rs`, `td_real.rs` expose routes, editor, delays and recovery. |
| 🟡 Storage management | `settings/sections/settings_local_storage.cpp` | `getStorageStatisticsFast`, `optimizeStorage` | Settings shows cache size and a cleanup target. [Background cleanup](STORAGE.md) checks size and age. No per-chat controls. |
| 🔵 About and diagnostics | `boxes/about_box.cpp` | `getOption` + local metadata | `shell.rs` displays versions, rendering, routing and storage summaries. |
| ❌ Built-in updates | `core/update_checker.cpp` | Local | Packaging exists separately. No client update check, installer handoff or rollback flow. |

## Evidence to collect next

1. **Sticker fallback:** compare the same WebP, TGS and WebM messages with auto-download enabled and disabled. Distinguish missing thumbnails, blocked downloads and decode failures before changing playback. Keep account data out of logs.
2. **Saved Messages:** check the sidebar, header, info panel, search and drawer together on a live account. Compare with an ordinary private chat after a reconnect.
3. **Bot replies and links:** verify an inline keyboard and a Telegram message preview separately. They need different actions even when both look like buttons.

These checks follow the owner's comparison screenshots. They do not change backlog order. The [release checks](MVP.md#2-owner-live-checks) still require owner evidence; screenshots alone cannot verify delivery, playback or reconnect behaviour.
