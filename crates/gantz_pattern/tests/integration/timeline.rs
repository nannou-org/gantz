//! The state of a `pat.timeline` node, as `pat/timeline-update` writes it.

use crate::common::{assert_pinned, new_pin_engine};

/// The state of a node that a timeline asked for two cycles, and the state
/// after an evaluation served the ask.
const SETUP: &str = r#"
(require "gantz/pattern-timeline")
(define conf '(expand #f () #f #f))
(define p (pat/fastcat (list (pat/pure (hash 'a 1)) (pat/pure (hash 'a 2 'b 'x)))))
(define (view st) (hash-ref st 'view))
(define asked (hash 'view (hash 'cycles (list 0.0 1.0) 'want (list 0.0 2.0))))
(define served (pat/timeline-update asked p 8 conf (quote ()) #f))
(define again (pat/timeline-update served p 8 conf (quote ()) #f))
"#;

#[test]
fn timeline_update() {
    let mut vm = new_pin_engine();
    vm.run(SETUP.to_string()).expect("setup");
    let rows: &[(&str, &str, &str)] = &[
        // An ask is served with one panel per key over the cycles of the
        // ask. They become the queried cycles, and the ask is cleared.
        (
            "an_ask_is_served",
            "(#f (0.0 2.0) #f 2)",
            "(list (hash-ref (view served) 'want)
                   (hash-ref (view served) 'queried)
                   (hash-ref (view served) 'stale)
                   (length (hash-ref served 'figures)))",
        ),
        (
            "the_visible_cycles_stay",
            "(0.0 1.0)",
            "(hash-ref (view served) 'cycles)",
        ),
        (
            "the_summary_is_text",
            "#t",
            "(string? (hash-ref served 'summary))",
        ),
        // With no ask, an evaluation keeps the figures and marks them
        // stale. A second one changes nothing.
        (
            "no_ask_marks_stale",
            "(#t 2 (0.0 2.0))",
            "(list (hash-ref (view again) 'stale)
                   (length (hash-ref again 'figures))
                   (hash-ref (view again) 'queried))",
        ),
        (
            "stale_state_stays",
            "#t",
            "(hash-ref (view (pat/timeline-update again p 8 conf (quote ()) #f)) 'stale)",
        ),
        // A state that is not a map, or an ask that is not two forward
        // cycles, is not served.
        (
            "no_state_marks_stale",
            "#t",
            "(hash-ref (view (pat/timeline-update '() p 8 conf (quote ()) #f)) 'stale)",
        ),
        (
            "a_backwards_ask_is_not_served",
            "(#t #f)",
            "(let ((st (pat/timeline-update
                        (hash 'view (hash 'want (list 2.0 1.0))) p 8 conf (quote ()) #f)))
               (list (hash-ref (view st) 'stale) (hash-contains? st 'figures)))",
        ),
        // A path on the playhead input is stored from the root graph. An
        // evaluation that brings no path keeps it, whether the input has a
        // connection or not.
        (
            "a_bind_sets_the_playhead_path",
            "((3 7) (3 7) (3 7))",
            "(let ((bound (pat/timeline-update served p 8 conf '(3) '(7))))
               (list (hash-ref (view bound) 'playhead)
                     (hash-ref (view (pat/timeline-update bound p 8 conf '(3) '())) 'playhead)
                     (hash-ref (view (pat/timeline-update bound p 8 conf '(3) #f)) 'playhead)))",
        ),
        // The revision of the figures goes up with each ask that is served,
        // and stays with an evaluation that serves none.
        (
            "the_revision_goes_up_with_each_served_ask",
            "(1 1 2)",
            "(let ((asked (hash-insert again 'view (hash-insert (view again) 'want (list 0.0 1.0)))))
               (list (hash-ref (view served) 'rev)
                     (hash-ref (view again) 'rev)
                     (hash-ref (view (pat/timeline-update asked p 8 conf (quote ()) #f)) 'rev)))",
        ),
        // A non-pattern input serves an ask with no tracks.
        (
            "a_non_pattern_gives_no_tracks",
            "(0 (0.0 2.0))",
            "(let ((st (pat/timeline-update asked 5 8 conf (quote ()) #f)))
               (list (length (hash-ref st 'figures)) (hash-ref (view st) 'queried)))",
        ),
    ];
    for (case, expected, expr) in rows {
        assert_pinned(&mut vm, case, expected, expr);
    }
}
