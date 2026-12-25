; The C64 side of `kff sid`: receives a tune and plays it. It runs in the tape
; buffer and in the free memory at $02a7, so a tune can use everything from
; $0400 on.
;
; C64 to host: "R" when ready for a tune, "N" or "P" when that key is pressed.
; Host to C64: records of length, address, data, also to set the parameters
; below; length 0 starts the tune. A byte while it plays asks for the next one.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ sid.s -o sid.prg && rm sid.o

.include "usb.inc"

RESIDENT = $0334
EXTRA   = $02a7
PORT    = $01

        jsr $e544               ; clear the screen
        sei
        usb_init
        ldx #0
copy:   lda image,x
        sta RESIDENT,x
        inx
        cpx #$0400-RESIDENT
        bne copy
        ldx #0
:       lda extra,x
        sta EXTRA,x
        inx
        cpx #$0300-EXTRA
        bne :-
        jmp receive

image:
.org RESIDENT
; The host stores these.
init:   jmp $ffff
play:   jmp $ffff
song:   .byte 0
bank:   .byte 0                 ; $01 for the tune
mode:   .byte 0                 ; 0: once per frame, 1: timer, $80: own interrupts
mask:   .byte 0                 ; for $dc0d: $81 with own interrupts, or $7f

receive:
        sei
        cld
        ldx #$ff
        txs
        lda #$37
        sta PORT
        lda #$7f                ; the tune is called without interrupts
        sta $dc0d
        ldx #$18
        lda #0
        sta $d01a
:       sta $d400,x
        dex
        bpl :-
        ldx #'R' & $7f
        jsr put

record: jsr get
        tax
        beq start
        jsr get
        sta to+1
        jsr get
        sta to+2
:       jsr get
        ldy #$34                ; RAM everywhere
        sty PORT
to:     sta $ffff
        ldy #$37
        sty PORT
        inc to+1
        bne :+
        inc to+2
:       dex
        bne :--
        beq record

start:  lda #$25                ; the KERNAL's 60 Hz, unless the tune sets it
        sta $dc04
        lda #$40
        sta $dc05
        lda #$11
        sta $dc0e
        lda #$0f
        sta $d418
        lda mask
        sta $dc0d
        lda bank
        sta PORT
        lda song
        jsr init
        lda mode
        bpl wait
        cli
        jmp *

wait:   lda #$37
        sta PORT
        if_received again
        lda mode
        bne timer
        lda $d011               ; bit 7 changes to 1 once per frame
        and #$80
        cmp last
        sta last
        beq wait
        bcc wait                ; it changed to 0
        bcs :+
timer:  lda $dc0d
        and #1
:       beq wait
        lda bank
        sta PORT
        jsr play
        jsr keys
        jmp wait
again:  lda USB_DATA
        jmp receive

last:   .byte 0
.assert * <= $0400, error, "too long"
.reloc
        .res $0400-RESIDENT-(*-image)

extra:
.org EXTRA
get:    if_received :+
        jmp get
:       lda USB_DATA
        rts

put:    if_sendable :+          ; sends X
        jmp put
:       stx USB_DATA
        rts

; Report a key once when it goes down. Called after each call of the tune.
keys:   lda #$37
        sta PORT
        ldx #'N' & $7f
        lda #$ef
        sta $dc00
        lda $dc01
        bpl :+
        ldx #'P' & $7f
        lda #$df
        sta $dc00
        lda $dc01
        and #2
        beq :+
        ldx #0
:       cpx held
        beq :+
        stx held
        txa
        beq :+
        if_sendable send        ; do not wait: the host may be gone
:       rts
send:   stx USB_DATA
        rts
held:   .byte 0
.assert * <= $0300, error, "too long"
.reloc
        .res $0300-EXTRA-(*-extra)
