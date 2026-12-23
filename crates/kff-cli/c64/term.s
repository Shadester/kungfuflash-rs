; The C64 side of `kff term`: a remote screen and keyboard over USB.
; The host draws; this stores what it sends and reports key presses.
;
; Host to C64: records of length, address, data; length 0 ends a frame.
; Address 0 is a scroll: the data is the old row to show in each of the 25
; rows. The rows are copied to a second screen $4000 higher, which the rest of
; the frame changes and its end shows. Addresses are always the first screen's.
; C64 to host: 0 when a scroll or a frame is done, or $80 | modifiers, PETSCII.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ term.s -o term.prg && rm term.o
;
; Add --asm-define ACIA for a 6551 at $de00 instead, to test in VICE.

.ifdef ACIA
ACIA_DATA   = $de00
ACIA_STATUS = $de01     ; bit 3: byte received, bit 4: ready to send
ACIA_COMMAND = $de02
ACIA_CONTROL = $de03
.else
USB_STATUS  = $de09     ; bit 7: byte received, bit 6: ready to send
USB_DATA    = $de0a
.endif

SHFLAG  = $028d         ; SHIFT 1, Commodore 2, CTRL 4
RPTFLG  = $028a         ; $80: all keys repeat
MODE    = $0291         ; $80: SHIFT+Commodore keeps the character set
NMINV   = $0318
GETIN   = $ffe4

SCREEN  = $0400         ; colours in bitmap mode
BITMAP  = $2000
OTHER   = $40           ; high byte distance between the two screens
ROWS    = 25

dest    = $fb
length  = $fd
source  = $fe

start:
        sei
        lda #<ignore            ; RUN/STOP+RESTORE would leave this program
        sta NMINV
        lda #>ignore
        sta NMINV+1
        lda #$80
        sta RPTFLG
        sta MODE

        lda $dd00               ; show the first screen
        ora #3
        sta $dd00

        lda #0                  ; black, and clear $2000-$3fff
        sta screen
        sta flip
        sta $d020
        sta $d021
        sta dest
        lda #>BITMAP
        sta dest+1
        lda #0
        tay
        ldx #32
clear:  sta (dest),y
        iny
        bne clear
        inc dest+1
        dex
        bne clear

        lda #$f0                ; light grey on black
        ldx #0
paint:  sta SCREEN,x
        sta SCREEN+$100,x
        sta SCREEN+$200,x
        sta SCREEN+$2e8,x
        inx
        bne paint

        lda $d011
        ora #$20                ; bitmap mode
        sta $d011
        lda #$18                ; colours at $0400, bitmap at $2000
        sta $d018

.ifdef ACIA
        sta ACIA_STATUS         ; reset
        lda #$0b
        sta ACIA_COMMAND
        lda #$1c                ; 4800 baud: slow enough to survive the IRQ
        sta ACIA_CONTROL
.endif
        cli

        lda #0                  ; ready
        jsr put

main:
.ifdef ACIA
        lda ACIA_STATUS
        and #$08
        bne record
.else
        bit USB_STATUS
        bmi record
.endif
        jsr GETIN
        beq main
        tax
        lda SHFLAG
        ora #$80
        jsr put
        txa
        jsr put
        jmp main

record:
        jsr get
        bne data
        lda flip
        beq stored
        dec flip
border: lda $d011               ; switch below the picture
        bpl border
        lda $dd00
        eor #1
        sta $dd00
        lda #0
stored: jsr put
        jmp main
data:   sta length
        jsr get
        sta dest
        jsr get
        beq scroll
        ora screen
        sta dest+1
        ldy #0
copy:   jsr get
        sta (dest),y
        iny
        cpy length
        bne copy
        jmp main

; Copy each row from the screen in use to the other one, and use that.
scroll: tay                     ; A is 0
order:  jsr get                 ; all of it first: copying is slow
        sta rows,y
        iny
        cpy #ROWS
        bne order

        lda screen
        eor #OTHER
        sta hidden
        ldy #0
row:    sty length
        lda bitmap_lo,y
        sta dest
        lda bitmap_hi,y
        ora hidden
        sta dest+1
        lda colours_lo,y
        sta colours+4
        lda colours_hi,y
        ora hidden
        sta colours+5
        lda rows,y
        tay
        lda bitmap_lo,y
        sta source
        lda bitmap_hi,y
        ora screen
        sta source+1
        lda colours_lo,y
        sta colours+1
        lda colours_hi,y
        ora screen
        sta colours+2

        ldx #0                  ; the addresses of the eight parts of a row
part:   lda source
        sta parts+1,x
        clc
        adc #40
        sta source
        lda source+1
        sta parts+2,x
        adc #0
        sta source+1
        lda dest
        sta parts+4,x
        clc
        adc #40
        sta dest
        lda dest+1
        sta parts+5,x
        adc #0
        sta dest+1
        txa
        clc
        adc #6
        tax
        cpx #48
        bne part

        ldx #39
parts:
.repeat 8
        lda $ffff,x
        sta $ffff,x
.endrepeat
colours:
        lda $ffff,x
        sta $ffff,x
        dex
        bpl parts

        ldy length
        iny
        cpy #ROWS
        beq copied
        jmp row

copied: lda hidden
        sta screen
        inc flip
        lda #0
        jsr put
        jmp main

; Wait for a byte. Z is set if it is 0.
get:
.ifdef ACIA
        lda ACIA_STATUS
        and #$08
        beq get
        lda ACIA_DATA
.else
        bit USB_STATUS
        bpl get
        lda USB_DATA
.endif
        rts

; Send A. Keeps A and X.
put:
.ifdef ACIA
        pha
wait:   lda ACIA_STATUS
        and #$10
        beq wait
        pla
        sta ACIA_DATA
.else
        bit USB_STATUS
        bvc put
        sta USB_DATA
.endif
        rts

ignore: rti

bitmap_lo:
.repeat ROWS, i
        .byte <(BITMAP + i * 320)
.endrepeat
bitmap_hi:
.repeat ROWS, i
        .byte >(BITMAP + i * 320)
.endrepeat
colours_lo:
.repeat ROWS, i
        .byte <(SCREEN + i * 40)
.endrepeat
colours_hi:
.repeat ROWS, i
        .byte >(SCREEN + i * 40)
.endrepeat

screen: .byte 0                 ; the one records go to: 0 or OTHER
hidden: .byte 0                 ; the other one, while copying
flip:   .byte 0                 ; 1: show `screen` at the end of the frame
rows:   .res ROWS
