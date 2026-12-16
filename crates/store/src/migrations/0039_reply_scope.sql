-- A channel reply ID is unique within its parent post.
CREATE TABLE scoped_messages (
    conversation_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    reply_to_id TEXT,
    sender_id TEXT,
    sender_name TEXT,
    created_at INTEGER NOT NULL,
    edited_at INTEGER,
    deleted INTEGER NOT NULL DEFAULT 0,
    body_html TEXT NOT NULL DEFAULT '',
    attachments_json TEXT NOT NULL DEFAULT '[]',
    reactions_json TEXT NOT NULL DEFAULT '[]',
    mentions_json TEXT NOT NULL DEFAULT '[]',
    sender_application_id TEXT,
    links_json TEXT NOT NULL DEFAULT '[]',
    subject TEXT,
    call_event_json TEXT,
    importance TEXT,
    reply_scope TEXT NOT NULL DEFAULT '' CHECK (reply_scope = COALESCE(reply_to_id, '')),
    PRIMARY KEY (conversation_id, reply_scope, message_id)
) WITHOUT ROWID;

INSERT INTO scoped_messages
SELECT conversation_id, message_id, reply_to_id, sender_id, sender_name, created_at,
       edited_at, deleted, body_html, attachments_json, reactions_json, mentions_json,
       sender_application_id, links_json, subject, call_event_json, importance,
       COALESCE(reply_to_id, '')
FROM messages;

CREATE TABLE scoped_search_keys (
    id INTEGER PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    reply_scope TEXT NOT NULL DEFAULT '',
    UNIQUE (conversation_id, reply_scope, message_id)
);

INSERT INTO scoped_search_keys
SELECT k.id, k.conversation_id, k.message_id, m.reply_scope
FROM search_keys k JOIN scoped_messages m USING (conversation_id, message_id)
WHERE m.deleted = 0;

DROP TABLE search_keys;
ALTER TABLE scoped_search_keys RENAME TO search_keys;
DELETE FROM message_search WHERE rowid NOT IN (SELECT id FROM search_keys);
INSERT INTO message_search(message_search) VALUES ('rebuild');

DROP TABLE messages;
ALTER TABLE scoped_messages RENAME TO messages;
CREATE INDEX messages_by_conversation_time ON messages (conversation_id, created_at DESC, message_id DESC, reply_scope DESC);
CREATE INDEX messages_by_id ON messages (conversation_id, message_id);
CREATE INDEX messages_by_sender ON messages (sender_id, created_at);
CREATE INDEX messages_by_sender_time ON messages (conversation_id, sender_id, created_at DESC, message_id DESC);
