; The C64 side of `kff debug`. Stays at $ce00. A byte from the host, a BRK or
; the RESTORE key stops the program; the host then reads and changes memory,
; including the registers saved here, and lets it go on.
;
; Host to C64:
;   "H"                             stop
;   "R", address, length            send memory (length 0 is 64 KiB)
;   "W", address, length, data      store memory, answers "W"
;   "G"                             go on
; C64 to host when it stops: 27, 0, reason (0: host, 1: BRK, 2: RESTORE,
; 3: it had already stopped).
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ debug.s -o debug.prg && rm debug.o
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA debug.s -o debug-vice.prg && rm debug.o

.include "usb.inc"

RESIDENT = $ce00
PORT    = $01
CINV    = $0314
CBINV   = $0316
NMINV   = $0318
NEW     = $a644
READY   = $a474

        ldx #0
copy:   lda image,x
        sta RESIDENT,x
        lda image+$100,x
        sta RESIDENT+$100,x
        inx
        bne copy
        usb_init
        jsr RESIDENT
        jsr NEW                 ; before the host stores a program
        lda #'H' & $7f
        jsr put
        jmp READY

image:
.org RESIDENT
        jmp install
; The host knows these addresses.
rega:   .byte 0
regx:   .byte 0
regy:   .byte 0
regp:   .byte 0
regpc:  .word 0
regsp:  .byte 0
port:   .byte 0                 ; $01 of the program
bank:   .byte 0                 ; $01 while R and W use memory

install:
        sei
        lda CINV+1
        cmp #>irq
        beq :+
        sta oldirq+1
        lda CINV
        sta oldirq
:       lda #<irq
        sta CINV
        lda #>irq
        sta CINV+1
        lda #<break
        sta CBINV
        lda #>break
        sta CBINV+1
        lda #<nmi
        sta NMINV
        lda #>nmi
        sta NMINV+1
        cli
        rts

irq:    if_received asked
        jmp (oldirq)
asked:  lda USB_DATA
        lda #0
        beq enter
break:  lda #1
        bne enter
nmi:    pha
        txa
        pha
        tya
        pha
        lda $dd0d               ; from the timer chip: not the key
        bmi :+
        lda stopped
        bne :+
        lda #2
        bne enter
:       pla
        tay
        pla
        tax
        pla
        rti

enter:  sta reason
        cld
        lda #1
        sta stopped
        lda PORT
        sta port
        sta bank
        ora #7
        sta PORT
        sta io
        pla
        sta regy
        pla
        sta regx
        pla
        sta rega
        pla
        sta regp
        pla
        sta regpc
        pla
        sta regpc+1
        tsx
        stx regsp
event:  lda #27
        jsr put
        lda #0
        jsr put
        lda reason
        jsr put

command:
        jsr get
        cmp #'R' & $7f
        beq read
        cmp #'W' & $7f
        beq write
        cmp #'G' & $7f
        beq go
        cmp #'H' & $7f
        bne command
        lda #3
        sta reason
        bne event

go:     ldx regsp
        txs
        lda regpc+1
        pha
        lda regpc
        pha
        lda regp
        pha
        ldx regx
        ldy regy
        lda port
        sta PORT
        lda #0
        sta stopped
        lda rega
        rti

read:   jsr range
:       ldx bank
        stx PORT
from:   lda $ffff
        ldx io
        stx PORT
        jsr put
        jsr next
        bne :-
        beq command

write:  jsr range
:       jsr get
        ldx bank
        stx PORT
to:     sta $ffff
        ldx io
        stx PORT
        jsr next
        bne :-
        lda #'W' & $7f
        jsr put
        jmp command

range:  jsr get
        sta from+1
        sta to+1
        jsr get
        sta from+2
        sta to+2
        jsr get
        sta count
        jsr get
        sta count+1
        rts

; Next address. Zero flag: that was the last one.
next:   inc from+1
        inc to+1
        bne :+
        inc from+2
        inc to+2
:       lda count
        bne :+
        dec count+1
:       dec count
        lda count
        ora count+1
        rts

get:    if_received :+
        jmp get
:       lda USB_DATA
        rts

put:    tax
:       if_sendable :+
        jmp :-
:       stx USB_DATA
        rts

oldirq: .word 0
count:  .word 0
io:     .byte 0
reason: .byte 0
stopped: .byte 0
.assert * <= RESIDENT+$200, error, "too long"
.reloc
        .res $200-(*-image)
