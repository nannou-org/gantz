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

;; The state of a `pat.timeline` node after an evaluation with the pattern
;; `p`.
;;
;; `st` is the state, a map. Its `view` entry is the map that the node shares
;; with each timeline that shows it. When `want` of the view is a list of two
;; cycles, the new state has the `figures` of `p` over them and their
;; `summary`. Those cycles become `queried` of the view, and `want` and
;; `stale` are cleared. Otherwise only `stale` of the view is set, as `p` may
;; differ from the pattern of the figures. A timeline that shows the node
;; then asks again. A node that nothing shows is never asked, and runs no
;; query.
;;
;; `res` is the number of slices that a signal is sampled over, and `conf`
;; the conf of `pat/plot-figures`.
(define (pat/timeline-update st p res conf)
  (let ((st (if (hash? st) st (hash))))
    (let ((view (let ((v (hash-try-get st 'view))) (if (hash? v) v (hash)))))
      (let ((want (hash-try-get view 'want)))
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
                (hash-insert (hash-insert view 'queried want) 'want #f)
                'stale
                #f)))
            (if (hash-try-get view 'stale)
                st
                (hash-insert st 'view (hash-insert view 'stale #t))))))))
