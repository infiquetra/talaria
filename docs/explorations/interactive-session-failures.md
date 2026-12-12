# What the retained flights show about interactive session failures

Only 7 of 839 retained Talaria recordings came from the interactive client (0.8%). The other 832 came from command invocations (99.2%). **No interactive failure cause reached the five-recording threshold for publication.** Counting pinned recordings as failed sessions would mostly measure command exits.

## Sample and definition

All 839 manifests identify Talaria 0.9.5. Recording starts span November 29 through December 10, 2026, in Coordinated Universal Time. Interactive starts span November 29 through December 8. All seven interactive recordings were inactive, readable through the end and contained application events. A recording represents one invocation. One invocation can contain multiple turns or reconnects.

For this measurement, a **failed session** is an interactive invocation with at least one of the following observations.

- A foreground create, resume or prompt request was rejected, a running turn received a gateway error, or a completion carried a failure status. A notice explicitly reporting an unsent or failed prompt, a lost session or an unsuccessful transcript refresh also qualifies. An affected invocation counts once, even if a later turn succeeds.
- An unexpected foreground disconnect had no observed recovery by the end, or a started foreground turn remained unsettled at the end. These are unresolved outcomes. The recording cannot establish that the user abandoned the session.
- The process recorded a panic or subprocess crash, or the invocation ended with a nonzero exit other than 129, 130 or 143. Those signal exits alone are insufficient evidence. A process failure identifies the outcome but does not assign fault to Talaria.

An ordinary disconnect at shutdown, an interrupted completion, a warning, a pin or a bookmark alone does not qualify. A turn that settles can still have failed. Check the completion status separately.

## Cause ranking

The denominator is the number of distinct interactive recordings meeting the definition above. Pool causes supported by fewer than five recordings into **other**. The pooled denominator also falls below five, so its exact count and the component counts are withheld. Percentages describe the qualifying recordings only.

| Rank | Cause and ownership | Recordings | Share |
| --- | --- | ---: | ---: |
| 1 | Other, including causes with insufficient evidence to assign ownership | Fewer than 5, pooled | 100% |
| | Causes eligible for a named row | 0 | 0% |

The ownership choices were Talaria defect, Talaria presentation gap, Hermes behavior and external provider or network. A rejected request can establish a failure while leaving ownership open. Assigning a transport loss to the provider, or an error reported by Hermes to Talaria, would require independent evidence. The archive supports no ordering among the four owners.

## What retention selects

| Archive observation | Count | Share of denominator |
| --- | ---: | ---: |
| Pinned recordings | 484 of 839 | 57.7% |
| Unpinned recordings | 355 of 839 | 42.3% |
| Pinned recordings from noninteractive commands | 479 of 484 | 99.0% |
| Pinned recordings with a nonzero-exit pin and no error- or fatal-severity event | 482 of 484 | 99.6% |

**Falsified control.** If every pin signified a recorded error, scanning the entire event stream of each pinned recording would find an error- or fatal-severity event. The 482 counterexamples above had a nonzero-exit pin in the manifest. The distinction matters even when a summary has no first error to inspect.

Talaria 0.9.5 explicitly pins unexpected disconnects, malformed frames, panics and subprocess crashes. Recorder drops, bookmarks and nonzero exits can also pin a recording. A remote procedure call error reply can carry error severity without requesting a pin. An ordinary gateway notification can carry a failed completion without marking the wire event as an error. If the client commits that failure as an error notice, the resulting `app.notice` **does** have error severity, but the notice writer does not request a pin.

Two user-visible failures can take a different path. Submitting after the link has stopped or the session has gone returns the draft and displays an informational notice. That presentation emits zero error-severity events of its own. The earlier cause may still have emitted one. Across the seven interactive recordings, the query found no recognized turn or failure notice in a recording entirely free of error or fatal events. Six recordings had warnings, and six contained a notice without a structured `error_kind`. A warning count cannot stand in for a failed-turn count.

Retention removes inactive, unpinned recordings oldest first when they exceed 14 days or their combined size exceeds 512 mebibytes. A notice-only failure is eligible for eviction unless another trigger pins it. The retained command mix and pin mix are measurable. The number and causes of evicted turns are unknown, so there is no defensible multiplier for turning this ranking into a population failure rate.

## Gateway version and recovery

The client reports Hermes v0.23.5 as its tested contract. The installed Hermes command reported v1.0.0 at analysis time. None of the 839 recordings yielded a gateway release in the structured fields queried below. Neither version can be assigned retrospectively to an interactive recording. There were no observed foreground method-not-found or invalid-parameter reply codes, and no recorded `session.reclaimed` notification in the seven interactive recordings. The share with an explicit reclamation marker is therefore 0%. The share caused by version drift before contract update #839, or by unannounced idle reclamation before recovery work #916, is unknown.

The connection manager (`hermes-client::Link`) can redial after a transport loss, reattach the session and replay missed events when the gateway supports replay. A gateway restart or a replay gap can require a transcript refresh. A definitive refusal stops retries, and a missing session can make the client abandon the foreground turn. A successful redial alone says nothing about whether the original turn finished.

Six of seven interactive recordings contained a disconnect event (85.7%, across socket roles). The query found no sequence showing unexpected foreground loss, successful resume and successful turn completion without a new submission. No started turn remained unmatched at the end of a recording. Neither result establishes a clean recovery rate or the user's reason for leaving. An unrecovered connection loss and a turn left visibly running are distinct outcomes.

## Reproducing the measurement

1. Run `talaria flight ls --all --json` on the local store. Require zero omitted rows. Count each indexed recording once. Group its manifest by command, version, pin reasons and start date. Use the manifest command `talaria` for the interactive cohort and check for `app.message`. In this archive the two selectors agreed. The other commands were workflow, fleet, doctor and profiles.
2. For each interactive recording run `talaria flight summary`. Verify the event count, inactive state and complete tail. Run `talaria flight causal --around-error` when the summary has a first error, or use the default last-event anchor otherwise. Use `talaria flight slice` with equal start and end sequence bounds to check the first error or the first event. Use the full ordered event stream for counts because these views show only a selection.
3. Scan every complete event for severity. For interactive recordings, match starts and settlements locally by turn, link a notice to its causing application message, and restrict wire failures to the foreground socket. Inspect the method and reply type for `session.create`, `session.resume`, `prompt.submit` and `prompt.replace_queued`. Inspect `error` during an active turn and `message.complete` status inside notification frames, including batch members and digest-verified attached frames. A missing, null or `complete` status is normal. Treat `interrupted` separately and other terminal statuses as failures, matching the sampled client.
4. For notices, match the client’s failure wording locally for a refused, unsent, failed or uncertain prompt, a failed turn, a lost session or a failed transcript refresh. Include error-level notices caused by a completion, gateway error or submission result. For recovery, follow unexpected foreground loss forward to a resume reply and then completion. A resubmission or intervening failure breaks the chain. For drift, check inbound reply codes −32601 and −32602. Check both foreground notification types and application message kinds for reclamation. For gateway release, look for a numeric three-part `code_version` or `gateway_version` in structured transport bodies, results and event payloads. Leave missing versions unknown.
5. Cross-check each interactive recording with the standalone Flight Recorder’s `flight_query_sql` tool. Count event rows, rows named `app.message` and rows whose lowercase severity is `error` or `fatal`. All seven row counts agreed with the stream scan, as did the presence of application and error events. Compute rates from distinct recordings, round to one decimal place, and pool small causes before reporting.

## Follow-up work

- **Talaria diagnostics and failure cards (#879 and #848).** Six of seven interactive recordings contain a notice without a structured cause. Start with the prompt and turn outcome, before formatting its notice. Emit a bounded `error_kind` such as `submit_not_sent`, `submit_outcome_unknown`, `provider_unavailable`, `session_gone` or `unknown`. Extend `TALARIA_SCRUB_ALLOWLIST` through `with_error_kinds`. Map unrecognized gateway values to `unknown`. Verify that the local failure card and the scrubbed bundle agree on the category, that the unsent and uncertain cases offer different next steps, and that private text and arbitrary peer-supplied values are absent. This addresses a measured diagnostic gap. The sample identifies no Talaria-owned runtime defect to prioritize by frequency.
- **Long-session release gate (#910).** Use the scripted gateway to drop a socket during a turn. Require a resume and replay, one completion, and no second submission. Repeat with a changed replay epoch and require a refresh or an explicit recovery failure. Reclaim an idle session before the next prompt and verify that the draft survives. End a turn with a provider failure delivered as an ordinary notification and verify that the turn settles, the next prompt works and the scrubbed category survives. Run these cases in the 20-turn PR check and interleave them in the 1,000-turn release-candidate run.
- **Remeasure after #839 and #916.** Record a bounded gateway release and an explicit recovery outcome at the point where the client knows them. Count interactive starts, failed turns and recoveries before retention using content-free counters. Those denominators would allow a comparison by gateway version and a direct estimate of which outcomes retention removes.
