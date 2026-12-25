; The C64 side of `kff midi` and `kff show`: stores what the host sends, in the
; SID or in memory, and reports the keyboard. The host does everything else.
;
; Host to C64:
;   0-$18, value                    SID register
;   $80 | length, address, data     memory, such as the screen (length 1-127)
;   $7f                             answer $7f: everything before is stored
;   $7d                             run the program at $1000. It asks `idle`, which
;                                   is always at $0810, when to return.
;   $7e                             answer $50 for NTSC or $51 for PAL
; C64 to host: these answers, and keys: column * 8 + row, plus $80 when it goes
; down.
; After a second without a byte the notes end, as the host is gone.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ midi.s -o midi.prg && rm midi.o
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA midi.s -o midi-vice.prg && rm midi.o

.include "usb.inc"

PALNTS  = $02a6
NMINV   = $0318
SCAN    = 5000          ; cycles between looks at the keyboard
SECOND  = 200           ; of these

        jmp start
        jmp idle
.assert * = $0813, error

start:  sei
        lda #<ignore            ; RUN/STOP+RESTORE would leave this program
        sta NMINV
        lda #>ignore
        sta NMINV+1
        jsr $e544               ; clear the screen
        usb_init
        ldx #$18
        lda #0
:       sta $d400,x
        dex
        bpl :-
        lda #$7f
        sta $dc0d
        lda $dc0d
        lda #<SCAN
        sta $dc04
        lda #>SCAN
        sta $dc05
        lda #$11
        sta $dc0e

main:   if_received byte
        lda $dc0d
        and #1
        beq main
        jsr tick
        jmp main

byte:   lda #SECOND
        sta patience
        jsr get
        bmi store
        cmp #$7f
        beq echo
        cmp #$7e
        beq hello
        cmp #$7d
        beq run
        tax
        jsr get
        sta $d400,x
        jmp main
echo:   tax
        jsr put
        jmp main
hello:  lda PALNTS
        and #1
        ora #$50
        tax
        jsr put
        jmp main

run:    lda #1
        sta held
        jsr $1000
        ldx #7                  ; report the key that ended it
        lda #0
:       sta before,x
        dex
        bpl :-
        jmp main

store:  and #$7f
        sta length
        jsr get
        sta to+1
        jsr get
        sta to+2
        ldy #0
next_byte:                      ; not with `get`: this loop sets the speed
        if_empty next_byte
        lda USB_DATA
to:     sta $ffff,y
        iny
        cpy length
        bne next_byte
        jmp main

tick:   lda patience
        beq keys
        dec patience
        bne keys
        lda #0
        sta $d404
        sta $d40b
        sta $d412
keys:   lda #$ff                ; a joystick looks like keys in all columns
        sta $dc00
        lda $dc01
        cmp #$ff
        bne done
        ldx #7
column: lda columns,x
        sta $dc00
        lda $dc01
        eor #$ff
        eor before,x
        beq next
        ldy #$ff                ; the first key that changed
:       iny
        lsr
        bcc :-
        if_sendable :+
        rts                     ; later
:       lda bits,y
        eor before,x
        sta before,x
        and bits,y
        beq :+
        lda #$80
:       sta code
        txa
        asl
        asl
        asl
        ora code
        sta code
        tya
        ora code
        sta USB_DATA
next:   dex
        bpl column
done:   rts

; Sets the carry if a byte has arrived, or if N, P or SPACE went down.
idle:   if_received leave
        ldy #1
        lda #$ef
        sta $dc00
        bit $dc01
        bpl :+
        lda #$df
        sta $dc00
        lda $dc01
        and #2
        beq :+
        lda #$7f
        sta $dc00
        lda $dc01
        and #$10
        beq :+
        dey
:       ldx held
        sty held
        clc
        bne :+
        tya
        lsr
:       rts
leave:  sec
        rts

get:    if_received :+
        jmp get
:       lda USB_DATA
        rts

put:    if_sendable :+          ; sends X
        jmp put
:       stx USB_DATA
        rts

ignore: rti

columns: .byte $fe, $fd, $fb, $f7, $ef, $df, $bf, $7f
bits:   .byte 1, 2, 4, 8, 16, 32, 64, 128
before: .res 8
patience: .byte 0
held:   .byte 0
code:   .byte 0
length: .byte 0
