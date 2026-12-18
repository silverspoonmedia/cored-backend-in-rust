import sqlite3
import sys

c = sqlite3.connect("file:" + sys.argv[1] + "?mode=ro", uri=True)
for table in ("activity_notification_reads", "ai_connections", "service_prices"):
    print(table, list(c.execute("select name, [unique], origin from pragma_index_list(?)", (table,))))
    print(" fk", list(c.execute("select id, [from], [table], on_update, on_delete from pragma_foreign_key_list(?)", (table,))))
