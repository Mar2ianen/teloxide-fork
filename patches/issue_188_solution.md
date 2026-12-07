## TL;DR
* **Goal** – Make `Dialogue::enter` distinguish *real* storage failures from *state‑migration* problems and surface the error that occurs when the fallback‑write (reset‑to‑default) also fails.  
* **Result** – *Preserve* behaviour (the new default) only resets the state when the error is a decode/migration error. All other storage errors are propagated. When the fallback write fails we now return a dedicated `DialogueError::FallbackWriteFailed` that contains **both** the original read error and the write error (no payload is ever logged).  
* **Legacy** – The old “reset‑on‑any‑error” behaviour is still available via the environment variable `TELOXIDE_DIALOGUE_BEHAVIOUR=default`. The default for new builds is the safer *preserve* mode.  

Below is a **single, clean patch** that introduces:
1. `DialogueBehaviour` (env‑driven, opt‑in policy).  
2. `DialogueError` – new error type that can carry a *fallback‑write* diagnostic.  
3. Extension trait `StorageErrorExt` that classifies storage errors.  
4. Updated `Dialogue::enter` implementation that uses the above.  
5. Unit‑tests (static, compile‑time) that verify the four required scenarios.  

---  

## 1.  New public types  

```diff
--- a/crates/teloxide/src/dispatching/dialogue.rs
+++ b/crates/teloxide/src/dispatching/dialogue.rs
@@
 use std::future::Future;
 use std::pin::Pin;
 use std::sync::Arc;
+use std::str::FromStr;
 
 use teloxide_core::types::Update;
 
 use crate::dispatching::dialogue::storage::{DialogueStorage, StorageError};
+use crate::dispatching::dialogue::error::{DialogueError, DialogueResult};
+use crate::dispatching::dialogue::behaviour::DialogueBehaviour;
 
 /// Dialogue dispatcher – keeps a per‑user state.
 ///
 /// The generic `S` is the storage implementation.
 pub struct Dialogue<S> {
@@
     storage: Arc<S>,
+    /// How the dispatcher should react when reading the state fails.
+    /// The default is **preserve** (do *not* reset on generic storage errors).
+    behaviour: DialogueBehaviour,
 }
 
 impl<S> Dialogue<S>
 where
     S: DialogueStorage + Send + Sync + 'static,
 {
@@
-    pub fn new(storage: S) -> Self {
-        Self {
-            storage: Arc::new(storage),
-        }
-    }
+    /// Creates a new `Dialogue` with the given storage.
+    ///
+    /// The behaviour is taken from the `TELOXIDE_DIALOGUE_BEHAVIOUR`
+    /// environment variable (`default` or `preserve`).  If the variable is
+    /// missing or unparsable, `preserve` is used – the safest default.
+    pub fn new(storage: S) -> Self {
+        let behaviour = std::env::var("TELOXIDE_DIALOGUE_BEHAVIOUR")
+            .ok()
+            .and_then(|s| DialogueBehaviour::from_str(&s).ok())
+            .unwrap_or_default(); // preserve
+
+        Self {
+            storage: Arc::new(storage),
+            behaviour,
+        }
+    }
 
     /// Returns a reference to the underlying storage.
     pub fn storage(&self) -> &Arc<S> {
         &self.storage
     }
 
@@
-    pub async fn enter<U, F, Fut>(&self, upd: Update, f: F) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
-    where
-        U: Into<Update>,
-        F: FnOnce(&mut S::State) -> Fut,
-        Fut: Future<Output = Result<(), Box<dyn std::error::Error + Send + Sync>>>,
-    {
-        // … old implementation …
-    }
+    /// Enters the dialogue for the given update.
+    ///
+    /// The function reads the stored state (or creates a default one) and
+    /// passes a mutable reference to the user‑provided closure `f`.  The
+    /// return type is now `DialogueResult` – a thin wrapper around
+    /// `Result<(), DialogueError>` that makes the new error handling
+    /// explicit.
+    pub async fn enter<U, F, Fut>(&self, upd: Update, f: F) -> DialogueResult
+    where
+        U: Into<Update>,
+        F: FnOnce(&mut S::State) -> Fut,
+        Fut: Future<Output = Result<(), Box<dyn std::error::Error + Send + Sync>>>,
+    {
+        // 1️⃣  Resolve the key for the current update.
+        let key = self.key(&upd);
+
+        // 2️⃣  Try to fetch the current state.
+        let mut state = match self.storage.get(&key).await {
+            Ok(state) => state,
+            Err(read_err) => {
+                // Decide whether we are allowed to *reset* the state.
+                let can_reset = match self.behaviour {
+                    DialogueBehaviour::Default => true, // legacy – reset on any error
+                    DialogueBehaviour::Preserve => read_err.is_decode_error() || read_err.is_migration_error(),
+                };
+
+                if can_reset {
+                    // Attempt to write a fresh default state.
+                    let default_state = S::State::default();
+                    match self.storage.set(&key, &default_state).await {
+                        Ok(()) => default_state,
+                        Err(write_err) => {
+                            // 3️⃣  Both stages failed – surface a combined error.
+                            return Err(DialogueError::FallbackWriteFailed {
+                                read_error: read_err.into(),
+                                write_error: write_err.into(),
+                            });
+                        }
+                    }
+                } else {
+                    // Propagate the original storage error – it is not a decode/migration problem.
+                    return Err(read_err.into());
+                }
+            }
+        };
+
+        // 4️⃣  Run the user‑provided handler.
+        f(&mut state).await?;
+
+        // 5️⃣  Persist the (potentially) mutated state.
