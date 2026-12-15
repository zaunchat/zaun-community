//! The images of custom emoji, stickers and member avatars on disk (§8.16, §8.3): staged
//! uploads past their window are dropped, trashed images are deleted once no expression or
//! avatar uses them, and, when the host sets its store, images none names (a crash between
//! writing one and committing its row) are removed.

use std::collections::HashSet;

use crate::Engine;
use crate::expression_store::ExpressionStore;
use crate::repo::expressions::{trash, uploads};
use crate::transport::{Control, Effects};

/// Trashed images handled per pass.
const TRASH_BATCH: usize = 256;

impl Engine {
    /// Where custom emoji and sticker images are kept, in place of memory. Images in it that
    /// no expression names are removed now.
    pub fn set_expression_store(&mut self, store: Box<dyn ExpressionStore>) {
        self.host.expression_store.0 = store;
        if let Err(e) = self.expression_orphans() {
            self.note(format!("expression images: {e}"));
        }
    }

    /// Drops expired staged uploads and deletes trashed images; runs with retention.
    pub(crate) fn expression_sweep(&mut self, now: u64, out: &mut Effects) {
        if let Err(e) = self.db.transaction(|tx| uploads::expire(tx, now)) {
            self.note(format!("expression uploads: {e}"));
        }
        if let Err(e) = self.expression_trash(out) {
            self.note(format!("expression trash: {e}"));
        }
    }

    fn expression_trash(&mut self, out: &mut Effects) -> Result<(), String> {
        let due = trash::take(self.db.conn(), TRASH_BATCH).map_err(|e| e.to_string())?;
        for (c, hash) in due {
            let store = &self.host.expression_store.0;
            let removed = self
                .db
                .transaction(|tx| {
                    // In use again (created anew since): only the trash row goes.
                    let unused = !trash::in_use(tx, c, &hash)?;
                    if unused {
                        store
                            .remove(c, &hash)
                            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
                    }
                    trash::forget(tx, c, &hash).map(|()| unused)
                })
                .map_err(|e: rusqlite::Error| e.to_string())?;
            // A big sticker's upload on the file servers goes with its file.
            if removed {
                out.control.push(Control::DropImage {
                    community: c,
                    sha3: hash,
                });
            }
        }
        Ok(())
    }

    fn expression_orphans(&mut self) -> Result<(), String> {
        let conn = self.db.conn();
        for c in trash::communities(conn).map_err(|e| e.to_string())? {
            let mut named: HashSet<Vec<u8>> = crate::repo::expressions::list(conn, c)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|e| e.sha3_256)
                .collect();
            // Member avatars share the store (§8.3).
            named.extend(crate::repo::members::avatar::hashes(conn, c).map_err(|e| e.to_string())?);
            // So do member banners and community pictures (§8.3 "Profiles", §8.1).
            named
                .extend(crate::repo::members::profile::hashes(conn, c).map_err(|e| e.to_string())?);
            named.extend(
                crate::repo::communities::pictures::hashes(conn, c).map_err(|e| e.to_string())?,
            );
            let store = &self.host.expression_store.0;
            for hash in store.list(c).map_err(|e| e.to_string())? {
                if !named.contains(hash.as_slice()) {
                    store.remove(c, &hash).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
}
