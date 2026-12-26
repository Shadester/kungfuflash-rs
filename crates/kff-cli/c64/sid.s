; The C64 side of `kff sid`: receives a tune and plays it. It runs in the tape
; buffer and in the free memory at $02a7 and $0200, so a tune can use everything from
; $0400 on.
;
; C64 to host: "R" when ready for a tune, "N", "P", "F" (F7) or "B" (F5) when
; that key is pressed.
; Host to C64: records of length, address, data, also to set the parameters
; below; length 0 starts the tune. A byte while it plays asks for the next one.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ sid.s -o sid.prg && rm sid.o
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA sid.s -o sid-vice.prg && rm sid.o

.include "usb.inc"

RESIDENT = $0334
EXTRA   = $02a7
CLOCK   = $0200
PORT    = $01
TIME    = $0400+40*9            ; the host puts the colon there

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
        ldx #clock_end-clock_image
:       lda clock_image-1,x
        sta CLOCK-1,x
        dex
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
        jsr zero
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
        jsr clock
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
        ldy #4                  ; try each key in the table, N first
scan:   lda columns-1,y
        sta $dc00
        lda $dc01
        and bits-1,y
        beq found
        dey
        bne scan
found:  ldx names,y             ; 0 if none is down
        cpx held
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

clock_image:
.org CLOCK
; Show the time. The host stores RTS here if the tune needs the screen.
clock:  lda $dc0a               ; minutes, in BCD
        ldx #0
        jsr two
        lda $dc09               ; seconds
        ldx #3
two:    pha
        lsr
        lsr
        lsr
        lsr
        ora #'0'
        sta TIME,x
        pla
        and #$0f
        ora #'0'
        sta TIME+1,x
        rts

; Start the timer for the tune, and the time.
zero:   lda $02a6               ; 1 for PAL: the clock counts 50 Hz, not 60
        lsr
        ror
        ora #$11
        sta $dc0e
        lda #0
        ldx #3
        sta $dc0f
:       sta $dc08,x             ; from hours to tenths, which start it
        dex
        bpl :-
        rts
; F5, F7, P and N: the column, the bit in it, and what to report.
columns: .byte $fe, $fe, $df, $ef
bits:    .byte $40, $08, $02, $80
names:   .byte 0, 'B' & $7f, 'F' & $7f, 'P' & $7f, 'N' & $7f
.assert * <= $0259, error, "too long"
.reloc
clock_end:
