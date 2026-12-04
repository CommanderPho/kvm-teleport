---
name: Local clipboard sync
overview: "Collapse the split clipboard gates into one local per-client setting: enabling clipboard on an outgoing client both sends to and accepts from that peer. Remove “Accept Clipboard From This Peer” from authorized-key (incoming) settings."
todos:
  - id: ipc-config
    content: Drop IncomingPeerConfig.clipboard_receive + SetIncomingPeerClipboardReceive; keep clipboard_send as bidirectional local gate (docs/comments)
    status: completed
  - id: receive-gate
    content: Gate ListenTask clipboard receive on clients with clipboard_send matching sender fingerprint/IP; push allow-list from Service
    status: completed
  - id: gtk-ui
    content: Remove KeyRow accept switch; retitle ClientRow to bidirectional sync; drop clipboard from authorized summary
    status: completed
  - id: readme
    content: Update README Clipboard Sync section for single per-client local gate
    status: completed
isProject: false
---

# Unify clipboard into a local per-client sync gate最新settings for this peer. ## Current vs desired model Today (two local stores, independent directions): - Send: `clipboard_send` on `[[clients]]` — ClientRow “Share Clipboard With This Peer” - Receive: `clipboard_receive` on `[authorized_fingerprints]` — KeyRow “Accept Clipboard From This Peer” Desired: - One local toggle on each **outgoing client** that means “sync clipboard with this peer” (this machine both **sends to** and **accepts from** that peer when connected). - No clipboard preference on authorized / incoming KeyRow. - The remote’s config never decides what lands on this clipboard; only this host’s client-row setting does. Both hosts still need their own local client toggle on for their participation (A sends only if A enabled the peer; B applies only if B enabled A as a client). ```mermaid flowchart LR subgraph hostA [Host A] CA[