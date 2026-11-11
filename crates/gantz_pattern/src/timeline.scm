;; The gantz/pattern-timeline module: the state of a `pat.timeline` node.
;;
;; Written for the prelude-free base engine. It uses primitive special forms
;; only. Names prefixed `pat//` are internal helpers and are not provided.

(require "gantz/pattern")
(require "gantz/pattern-plot")

(provide pat/timeline-update)

;; Whether `x` is a list of a start and a later end, both numbers, as the
;; cycles of a view are.
(define (pat//cycles? x)
  (if (list? x)
      (if (= (length x) 2)
          (if (if (number? (car x)) (number? (car (cdr x))) #f)
              (< (car x) (car (cdr x)))
              #f)
          #f)
      #f))

;; The `playhead` entry of the view of a `pat.timeline` node after an
;; evaluation: the path of the node whose state is the playhead, from the
;; root graph.
;;
;; `now` is the entry that the view has. `here` is the path of the graph of
;; the timeline node. `bind` is the value of the playhead input: a path
;; within that graph, from a `bind` node. Only a pull evaluation
;; reaches a `bind` node. Any other evaluation brings no path, as does an
;; input with no connection, and the entry stays as it is. A timeline that
;; queues a pull evaluation clears the entry first.
(define (pat//timeline-playhead now here bind)
  (if (if (list? bind) (not (empty? bind)) #f)
      (append here bind)
      now))

;; The revision of the figures of the view `view`, an integer that starts at
;; 0.
(define (pat//timeline-rev view)
  (let ((rev (hash-try-get view 'rev)))
    (if (integer? rev) rev 0)))

;; The state of a `pat.timeline` node after an evaluation with the pattern
;; `p`.
;;
;; `st` is the state, a map. Its `view` entry is the map that the node shares
;; with each timeline that shows it. When `want` of the view is a list of two
;; cycles, the new state has the `figures` of `p` over them and their
;; `summary`. Those cycles become `queried` of the view, `want` and `stale`
;; are cleared, and `rev` of the view goes up by one, as the figures are
;; new. Otherwise only `stale` of the view is set, as `p` may
;; differ from the pattern of the figures. A timeline that shows the node
;; then asks again. A node that nothing shows is never asked, and runs no
;; query.
;;
;; `res` is the number of slices that a signal is sampled over, and `conf`
;; the conf of `pat/plot-figures`. `here` and `bind` give the `playhead` of
;; the view. See `pat//timeline-playhead`.
(define (pat/timeline-update st p res conf here bind)
  (let ((st (if (hash? st) st (hash))))
    (let ((old (let ((v (hash-try-get st 'view))) (if (hash? v) v (hash)))))
      (let ((playhead (pat//timeline-playhead (hash-try-get old 'playhead) here bind)))
        (let ((moved (not (equal? playhead (hash-try-get old 'playhead)))))
          (let ((view (if moved (hash-insert old 'playhead playhead) old))
                (want (hash-try-get old 'want)))
            (if (pat//cycles? want)
                (let ((m (pat/plot-figures
                          (pat/plot-data
                           p
                           (pat/span (pat/rationalize (car want))
                                     (pat/rationalize (car (cdr want))))
                           res)
                          conf)))
                  (hash-insert
                   (hash-insert
                    (hash-insert st 'figures (hash-ref m 'figures))
                    'summary
                    (hash-ref m 'summary))
                   'view
                   (hash-insert
                    (hash-insert
                     (hash-insert (hash-insert view 'queried want) 'want #f)
                     'stale
                     #f)
                    'rev
                    (+ 1 (pat//timeline-rev view)))))
                (if (hash-try-get view 'stale)
                    (if moved (hash-insert st 'view view) st)
                    (hash-insert st 'view (hash-insert view 'stale #t))))))))))
